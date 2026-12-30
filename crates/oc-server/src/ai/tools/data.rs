// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

//! The tools that let AI use every part of a canvas, not only its text (ADR-092, docs/45 §4.5a):
//! databases (`db_update`), boards (`board_update`), comments, the page's title and icon, and the
//! references new blocks make. Spreadsheets are in [`super::sheet`].

use std::collections::HashSet;

use serde_json::{Map as JsonMap, Value, json};
use yrs::types::ToJson;
use yrs::{Any, Array, ArrayPrelim, Doc, Map, MapPrelim, MapRef, Out, ReadTxn, Transact, WriteTxn};
use yrs::{ArrayRef, TransactionMut};

use oc_model::import::json_to_any;
use oc_model::roots;

use super::ToolError;
use super::read;
use super::write::{self, Step, scratch, sub_array, sub_map};

/// Most changes in one call.
pub const MAX_CHANGES: usize = 200;
/// More rows, or shapes, deleted than this need `confirm: true`.
const CONFIRM_ROWS: usize = 50;
const CONFIRM_SHAPES: usize = 20;
const MAX_FORMULA: usize = 4096;
const VIEWS: [&str; 6] = [
    "table", "board", "calendar", "gallery", "timeline", "workload",
];
pub const TONES: [&str; 8] = [
    "gray", "red", "amber", "green", "blue", "purple", "pink", "accent",
];

pub(super) fn bad(m: impl Into<String>) -> ToolError {
    ToolError::BadInput(m.into())
}

/// Names the change an error is about.
pub(super) fn at(n: usize, e: ToolError) -> ToolError {
    match e {
        ToolError::BadInput(m) => bad(format!("ops[{n}]: {m}")),
        ToolError::NotFound(m) => ToolError::NotFound(format!("ops[{n}]: {m}")),
        other => other,
    }
}

pub(super) fn text<'a>(v: &'a Value, key: &str) -> Result<&'a str, ToolError> {
    v[key]
        .as_str()
        .filter(|s| !s.trim().is_empty())
        .ok_or_else(|| bad(format!("{key} is required")))
}

pub(super) fn changes(input: &Value) -> Result<&Vec<Value>, ToolError> {
    input["ops"]
        .as_array()
        .filter(|o| !o.is_empty() && o.len() <= MAX_CHANGES)
        .ok_or_else(|| bad(format!("ops must be a list of 1 to {MAX_CHANGES} changes")))
}

pub(super) fn json_at<T: ReadTxn>(txn: &T, v: &impl ToJson) -> Value {
    oc_model::doc::any_to_json(&v.to_json(txn))
}

/// Runs `f` on a scratch copy and answers the update with what `f` returned.
pub(super) fn change(doc: &Doc, f: impl FnOnce(&Doc) -> Result<Value, ToolError>) -> Step {
    let s = scratch(doc);
    let before = s.transact().state_vector();
    let answer = f(&s)?;
    let update = s.transact().encode_state_as_update_v1(&before);
    Ok((Some(update), answer))
}

fn confirm(input: &Value, question: String) -> Result<(), ToolError> {
    if input["confirm"] == true {
        return Ok(());
    }
    Err(ToolError::ConfirmationRequired(format!(
        "{question} Repeat the call with \"confirm\": true."
    )))
}

fn list(v: &Value, key: &str) -> Result<Vec<String>, ToolError> {
    v[key]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(String::from))
                .collect::<Vec<_>>()
        })
        .filter(|l| !l.is_empty())
        .ok_or_else(|| bad(format!("{key} must be a list of ids")))
}

fn get_array(txn: &mut TransactionMut, m: &MapRef, key: &str) -> ArrayRef {
    match sub_array(txn, m, key) {
        Some(a) => a,
        None => m.insert(txn, key, ArrayPrelim::default()),
    }
}

pub(super) fn get_map(txn: &mut TransactionMut, m: &MapRef, key: &str) -> MapRef {
    match sub_map(txn, m, key) {
        Some(x) => x,
        None => m.insert(txn, key, MapPrelim::default()),
    }
}

/// Removes every occurrence of `id` and, with `to`, puts it back at that index.
pub(super) fn place(txn: &mut TransactionMut, a: &ArrayRef, id: &str, to: Option<u32>) {
    for i in (0..a.len(txn)).rev() {
        if matches!(a.get(txn, i), Some(Out::Any(Any::String(s))) if &*s == id) {
            a.remove(txn, i);
        }
    }
    if let Some(i) = to {
        let end = a.len(txn);
        a.insert(txn, i.min(end), Any::from(id));
    }
}

// ---------- references of new blocks ----------

/// What a new block points at must be there, and is written the way it is stored: a chart may give
/// its range in A1 and its fields by name; an embed's provider follows from its address.
pub(super) fn resolve_nodes(d: &Value, nodes: &mut [Value]) -> Result<(), ToolError> {
    for n in nodes {
        let has = |root: &str, id: &Value| {
            id.as_str()
                .is_some_and(|i| d[root].get(i).is_some_and(Value::is_object))
        };
        let ty = n["type"].as_str().unwrap_or_default().to_string();
        let own = match ty.as_str() {
            "database" => Some(("databases", "dbId", "db_create makes one")),
            "board" => Some(("boards", "boardId", "board_add_shapes makes one")),
            "spreadsheet" => Some(("sheets", "sheetId", "sheet_write makes one")),
            _ => None,
        };
        if let Some((root, key, hint)) = own
            && !has(root, &n["attrs"][key])
        {
            return Err(ToolError::NotFound(format!(
                "no {ty} with {key} {} on this page; {hint}",
                n["attrs"][key]
            )));
        }
        if ty == "chart" {
            chart(d, &mut n["attrs"])?;
        }
        if ty == "embed" {
            let url = n["attrs"]["url"].as_str().unwrap_or_default();
            let Some(p) = embed_provider(url) else {
                return Err(bad(format!(
                    "{url:?} cannot be embedded (YouTube, Vimeo, Loom, Figma and Google Maps can); use a bookmark"
                )));
            };
            n["attrs"]["provider"] = json!(p);
        }
        if let Some(c) = n.get_mut("content").and_then(Value::as_array_mut) {
            resolve_nodes(d, c)?;
        }
    }
    Ok(())
}

fn embed_provider(url: &str) -> Option<&'static str> {
    let rest = url.strip_prefix("https://")?;
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host = host.trim_start_matches("www.").trim_start_matches("m.");
    Some(match host {
        "youtube.com" | "youtu.be" | "youtube-nocookie.com" => "youtube",
        "vimeo.com" | "player.vimeo.com" => "vimeo",
        "loom.com" => "loom",
        "figma.com" => "figma",
        "google.com" | "maps.google.com"
            if host.starts_with("maps") || path.starts_with("maps") =>
        {
            "maps"
        }
        _ => return None,
    })
}

fn chart(d: &Value, a: &mut Value) -> Result<(), ToolError> {
    if a["kind"].as_str().is_none_or(str::is_empty) {
        a["kind"] = json!("bar");
    }
    if a["src"].as_str().is_none_or(str::is_empty) {
        a["src"] = json!(if a["dbId"].is_string() { "db" } else { "sheet" });
    }
    if a["src"] == "db" {
        let id = a["dbId"].as_str().unwrap_or_default();
        let db = read::database(d, id)?;
        for key in ["groupBy", "field"] {
            if let Some(f) = a[key].as_str().filter(|f| !f.is_empty()) {
                let id =
                    read::field_id(db, f).ok_or_else(|| bad(format!("chart: no field {f:?}")))?;
                a[key] = json!(id);
            }
        }
        if a["groupBy"].as_str().is_none_or(str::is_empty) {
            return Err(bad("chart: groupBy (a field of the database) is required"));
        }
        if a["agg"].as_str().is_none_or(str::is_empty) {
            a["agg"] = json!("count");
        }
        return Ok(());
    }
    let id = a["sheetId"].as_str().unwrap_or_default().to_string();
    let block = d["sheets"]
        .get(&id)
        .filter(|b| b.is_object())
        .ok_or_else(|| ToolError::NotFound(format!("chart: no spreadsheet {id:?}")))?;
    let Some(range) = a["range"].as_str().map(str::to_string) else {
        return if a["r0"].is_string() {
            Ok(())
        } else {
            Err(bad(
                "chart: range is required, for example \"Sheet1!A1:B6\"",
            ))
        };
    };
    let books = oc_sheet::block::book_sheets(block);
    let (book, r) = super::sheet::find_range(&books, a["sheet"].as_str(), &range)?;
    let ids = (
        book.rows.get(r.r0).zip(book.rows.get(r.r1)),
        book.cols.get(r.c0).zip(book.cols.get(r.c1)),
    );
    let (Some((r0, r1)), Some((c0, c1))) = ids else {
        return Err(bad(format!("chart: {range} is outside the sheet")));
    };
    for (k, v) in [
        ("sheet", &book.id),
        ("r0", r0),
        ("r1", r1),
        ("c0", c0),
        ("c1", c1),
    ] {
        a[k] = json!(v);
    }
    if let Some(o) = a.as_object_mut() {
        o.remove("range");
    }
    Ok(())
}

// ---------- databases ----------

pub(super) fn is_computed(ty: &str) -> bool {
    matches!(ty, "formula" | "rollup")
}

fn field_map<T: ReadTxn>(txn: &T, db: &MapRef, fid: &str) -> Option<(u32, MapRef)> {
    let fields = sub_array(txn, db, "fields")?;
    (0..fields.len(txn)).find_map(|i| match fields.get(txn, i) {
        Some(Out::YMap(m)) if json_at(txn, &m)["id"] == fid => Some((i, m)),
        _ => None,
    })
}

fn fields_of<T: ReadTxn>(txn: &T, db: &MapRef) -> Value {
    sub_array(txn, db, "fields").map_or(json!([]), |a| json_at(txn, &a))
}

fn need_field(fields: &Value, key: &str) -> Result<Value, ToolError> {
    let id = read::field_id(&json!({"fields": fields}), key)
        .ok_or_else(|| ToolError::NotFound(format!("no field {key:?}")))?;
    let mut all = fields.as_array().into_iter().flatten();
    Ok(all
        .find(|f| f["id"] == id.as_str())
        .cloned()
        .unwrap_or_default())
}

fn rows_of<T: ReadTxn>(txn: &T, db: &MapRef) -> Vec<(String, MapRef)> {
    let Some(rows) = sub_map(txn, db, "rows") else {
        return vec![];
    };
    rows.iter(txn)
        .filter_map(|(k, v)| match v {
            Out::YMap(m) => Some((k.to_string(), m)),
            _ => None,
        })
        .collect()
}

/// Sets what makes a field a formula, a relation or a rollup, as the editor does
/// (`web/packages/database/src/formula/model.ts`).
pub(super) fn define(
    txn: &mut TransactionMut,
    dbs: &MapRef,
    db_id: &str,
    fid: &str,
    spec: &Value,
) -> Result<(), ToolError> {
    let db = sub_map(txn, dbs, db_id)
        .ok_or_else(|| ToolError::NotFound(format!("no database {db_id:?}")))?;
    let fields = fields_of(txn, &db);
    let (_, f) = field_map(txn, &db, fid).ok_or_else(|| bad("the field cannot be changed"))?;
    if let Some(src) = spec["formula"].as_str() {
        if src.len() > MAX_FORMULA {
            return Err(bad("a formula is at most 4 KB"));
        }
        let c = oc_formula::check_json(&json!({"fields": fields, "id": fid, "formula": src}));
        if c["ok"] != true {
            let e = &c["error"];
            let why = e["msg"]
                .as_str()
                .or(e["err"].as_str())
                .unwrap_or("not a formula");
            return Err(bad(format!(
                "formula {src:?}: {why}. Fields are read as prop(\"Name\")."
            )));
        }
        f.insert(txn, "type", "formula");
        f.insert(txn, "formula", json_to_any(&c["normalized"]));
    } else if !spec["relation"].is_null() {
        let r = &spec["relation"];
        let target = r["dbId"]
            .as_str()
            .or(r.as_str())
            .unwrap_or_default()
            .to_string();
        let dst = sub_map(txn, dbs, &target).ok_or_else(|| {
            ToolError::NotFound(format!("relation: no database {target:?} on this page"))
        })?;
        let mut rel = json!({"db": target});
        if r["twoWay"] != false {
            let back = write::new_id("f");
            let name = match r["backName"].as_str() {
                Some(n) => n.to_string(),
                None => json_at(txn, &db)["name"]
                    .as_str()
                    .unwrap_or("Related")
                    .to_string(),
            };
            let twin = json!({"id": back, "name": name, "type": "relation", "options": null,
                "rel": {"db": db_id, "two": true, "back": fid}});
            get_array(txn, &dst, "fields").push_back(txn, plain_map(&twin));
            for (_, row) in rows_of(txn, &dst) {
                row.insert(txn, back.as_str(), json_to_any(&json!([])));
            }
            rel = json!({"db": target, "two": true, "back": back});
        }
        f.insert(txn, "type", "relation");
        f.insert(txn, "rel", json_to_any(&rel));
        for (_, row) in rows_of(txn, &db) {
            row.insert(txn, fid, json_to_any(&json!([])));
        }
    } else if spec["rollup"].is_object() {
        let r = &spec["rollup"];
        let through = need_field(&fields, text(r, "relation")?)?;
        let target = through["rel"]["db"]
            .as_str()
            .ok_or_else(|| bad("rollup: relation must name a relation field"))?
            .to_string();
        let func = r["fn"].as_str().unwrap_or("count");
        if !["count", "sum", "percent", "earliest", "latest"].contains(&func) {
            return Err(bad("rollup: fn is count, sum, percent, earliest or latest"));
        }
        let mut roll = json!({"rel": through["id"], "fn": func});
        if let Some(name) = r["field"].as_str() {
            let there = sub_map(txn, dbs, &target).map(|t| fields_of(txn, &t));
            roll["f"] = need_field(&there.unwrap_or_default(), name)?["id"].clone();
        } else if func != "count" {
            return Err(bad(format!(
                "rollup: {func} needs a field of the related database"
            )));
        }
        f.insert(txn, "type", "rollup");
        f.insert(txn, "roll", json_to_any(&roll));
    } else {
        return Err(bad(
            "a formula field needs formula, a relation needs relation: {dbId}, a rollup needs rollup: {relation, field, fn}",
        ));
    }
    f.insert(txn, "options", Any::Null);
    let keep = json_at(txn, &f)["type"]
        .as_str()
        .unwrap_or_default()
        .to_string();
    for (ty, key) in [
        ("formula", "formula"),
        ("relation", "rel"),
        ("rollup", "roll"),
    ] {
        if ty != keep {
            f.remove(txn, key);
        }
    }
    Ok(())
}

/// A Y.Map whose values are plain JSON.
fn plain_map(v: &Value) -> MapPrelim {
    let o = v.as_object().cloned().unwrap_or_default();
    o.iter()
        .map(|(k, x)| (k.as_str(), yrs::In::Any(json_to_any(x))))
        .collect()
}

/// The other side of a two-way relation keeps working on its own, one way.
fn unpair(txn: &mut TransactionMut, dbs: &MapRef, field: &Value) {
    let rel = &field["rel"];
    let (Some(target), Some(back)) = (rel["db"].as_str(), rel["back"].as_str()) else {
        return;
    };
    let Some(dst) = sub_map(txn, dbs, target) else {
        return;
    };
    if let Some((_, f)) = field_map(txn, &dst, back) {
        let db = json_at(txn, &f)["rel"]["db"].clone();
        f.insert(txn, "rel", json_to_any(&json!({"db": db})));
    }
}

/// Follows a relation cell to the other side: `before` and `next` are target row ids.
pub(super) fn sync_back(
    txn: &mut TransactionMut,
    dbs: &MapRef,
    field: &Value,
    row: &str,
    before: &Value,
    next: &Value,
) {
    let rel = &field["rel"];
    if rel["two"] != true || rel["file"].is_string() {
        return;
    }
    let (Some(target), Some(back)) = (rel["db"].as_str(), rel["back"].as_str()) else {
        return;
    };
    let Some(rows) = sub_map(txn, dbs, target).and_then(|d| sub_map(txn, &d, "rows")) else {
        return;
    };
    let ids = |v: &Value| -> HashSet<String> {
        let a = v.as_array().into_iter().flatten();
        a.filter_map(|x| x.as_str().map(String::from)).collect()
    };
    let (old, new) = (ids(before), ids(next));
    for t in old.symmetric_difference(&new) {
        let Some(r) = sub_map(txn, &rows, t) else {
            continue;
        };
        let mut cur = json_at(txn, &r)[back]
            .as_array()
            .cloned()
            .unwrap_or_default();
        cur.retain(|x| x != row);
        if new.contains(t) {
            cur.push(json!(row));
        }
        r.insert(txn, back, json_to_any(&Value::Array(cur)));
    }
}

/// A cell's text as a value of another type (as `coerce` in the editor); `None` clears it.
fn coerce(t: &str, ty: &str) -> Value {
    let t = t.trim();
    let num = |s: String| s.parse::<f64>().ok().filter(|n| n.is_finite());
    match ty {
        "checkbox" => json!(["true", "yes", "y", "x", "1"].contains(&t.to_lowercase().as_str())),
        "tags" => t
            .split(',')
            .map(str::trim)
            .filter(|x| !x.is_empty())
            .map(|x| json!(x))
            .collect(),
        _ if t.is_empty() => Value::Null,
        "number" => num(t
            .chars()
            .filter(|c| !matches!(c, ',' | '%' | ' '))
            .collect())
        .map_or(Value::Null, |n| json!(n)),
        "progress" => num(t.trim_end_matches('%').trim().to_string())
            .map_or(Value::Null, |n| json!(n.clamp(0.0, 100.0))),
        "date" => {
            oc_model::export::iso_date(&t.replace('/', "-")).map_or(Value::Null, |d| json!(d))
        }
        "person" => Value::Null,
        _ => json!(t),
    }
}

fn options(v: &Value) -> Result<Vec<Value>, ToolError> {
    let list = v.as_array().ok_or_else(|| bad("options must be a list"))?;
    let mut out: Vec<Value> = Vec::new();
    for o in list {
        let name = o.as_str().or(o["v"].as_str()).unwrap_or_default().trim();
        if name.is_empty() {
            return Err(bad("an option is a name, or {v: name, c: colour}"));
        }
        let tone = o["c"].as_str().filter(|c| TONES.contains(c));
        if !out.iter().any(|x| x["v"] == name) {
            let next = TONES[1..7][out.len() % 6];
            out.push(json!({"v": name, "c": tone.unwrap_or(next)}));
        }
    }
    Ok(out)
}

fn retype(
    txn: &mut TransactionMut,
    dbs: &MapRef,
    db: &MapRef,
    field: &Value,
    ty: &str,
) -> Result<(), ToolError> {
    let fid = field["id"].as_str().unwrap_or_default();
    if field["type"] == ty {
        return Ok(());
    }
    if field["type"] == "title" || ty == "title" {
        return Err(bad("the title field keeps its type"));
    }
    if !write::FIELD_TYPES.contains(&ty) || is_computed(ty) || ty == "relation" {
        return Err(bad(format!(
            "type {ty:?}: use one of the plain types, or give formula, relation or rollup"
        )));
    }
    unpair(txn, dbs, field);
    let (_, f) = field_map(txn, db, fid).ok_or_else(|| bad("the field cannot be changed"))?;
    let mut seen: Vec<Value> = match field["options"].as_array() {
        Some(o) if ["status", "select", "tags"].contains(&ty) => o.clone(),
        _ => vec![],
    };
    for (_, row) in rows_of(txn, db) {
        let old = json_at(txn, &row)[fid].clone();
        let v = coerce(&read::cell_text(&old), ty);
        if ["status", "select", "tags"].contains(&ty) {
            let used = v.as_array().cloned().unwrap_or_else(|| vec![v.clone()]);
            seen.extend(used.into_iter().filter(Value::is_string));
        }
        row.insert(txn, fid, json_to_any(&v));
    }
    f.insert(txn, "type", ty);
    f.insert(txn, "options", json_to_any(&json!(options(&json!(seen))?)));
    for k in ["formula", "rel", "roll"] {
        f.remove(txn, k);
    }
    Ok(())
}

/// View settings with fields given by name or id, in the stored form (docs/15 §4).
fn view_prefs(fields: &Value, p: &Value) -> Result<JsonMap<String, Value>, ToolError> {
    let id = |k: &Value| -> Result<Value, ToolError> {
        let k = k
            .as_str()
            .ok_or_else(|| bad("a field is named by its name or id"))?;
        Ok(need_field(fields, k)?["id"].clone())
    };
    let ids = |v: &Value| -> Result<Value, ToolError> {
        let a = v
            .as_array()
            .ok_or_else(|| bad("must be a list of fields"))?;
        Ok(Value::Array(a.iter().map(&id).collect::<Result<_, _>>()?))
    };
    let mut out = JsonMap::new();
    for (k, v) in p
        .as_object()
        .ok_or_else(|| bad("prefs must be an object"))?
    {
        let v = match (k.as_str(), v) {
            (_, Value::Null) => Value::Null,
            ("group" | "date", v) => id(v)?,
            ("cover", v) if v == "none" || v == "color" => v.clone(),
            ("cover", v) => id(v)?,
            ("fields" | "hidden", v) => ids(v)?,
            ("widths", v) => {
                let mut w = JsonMap::new();
                for (f, px) in v.as_object().into_iter().flatten() {
                    let f = id(&json!(f))?;
                    w.insert(f.as_str().unwrap_or_default().to_string(), px.clone());
                }
                Value::Object(w)
            }
            ("sorts", v) => {
                let mut l = Vec::new();
                for s in v.as_array().into_iter().flatten() {
                    let down = s["dir"] == -1 || s["dir"] == "desc";
                    l.push(json!({"f": id(&s["f"])?, "dir": if down { -1 } else { 1 }}));
                }
                out.insert("sort".into(), l.first().cloned().unwrap_or_default());
                Value::Array(l)
            }
            ("filters", v) => {
                let mut l = Vec::new();
                for f in v.as_array().into_iter().flatten() {
                    let mut r = f.clone();
                    if r["vals"].is_null() && r["op"].is_null() {
                        return Err(bad("a filter is {f, vals: [..]} or {f, op, v}"));
                    }
                    r["f"] = id(&f["f"])?;
                    l.push(r);
                }
                let first = l.iter().find(|f| f["vals"].is_array()).cloned();
                out.insert("filter".into(), first.unwrap_or_default());
                Value::Array(l)
            }
            ("q" | "cal" | "tl", v) => v.clone(),
            (other, _) => return Err(bad(format!("unknown view setting {other:?}"))),
        };
        out.insert(k.clone(), v);
    }
    Ok(out)
}

/// `db_update`: everything about a database but its cells (those are `db_upsert_rows`).
pub fn db_update(doc: &Doc, input: &Value) -> Step {
    let db_id = text(input, "dbId")?.to_string();
    let d = read::doc_json(doc);
    let db_json = read::database(&d, &db_id)?;
    let ops = changes(input)?;
    let of = |op: &str| ops.iter().filter(|o| o["op"] == op).count();
    if of("deleteField") > 0 {
        let names: Vec<_> = ops
            .iter()
            .filter(|o| o["op"] == "deleteField")
            .filter_map(|o| o["field"].as_str())
            .collect();
        confirm(
            input,
            format!("Delete {} and every value in it?", names.join(", ")),
        )?;
    }
    let rows: usize = ops
        .iter()
        .filter(|o| o["op"] == "deleteRows")
        .map(|o| o["rowIds"].as_array().map_or(0, Vec::len))
        .sum();
    if rows > CONFIRM_ROWS {
        confirm(input, format!("Delete {rows} rows?"))?;
    }
    let known: HashSet<String> = db_json["rows"]
        .as_object()
        .map(|r| r.keys().cloned().collect())
        .unwrap_or_default();
    change(doc, |s| {
        let mut txn = s.transact_mut();
        let dbs = txn.get_or_insert_map(roots::DATABASES);
        let mut made = Vec::new();
        for (n, op) in ops.iter().enumerate() {
            db_op(&mut txn, &dbs, &db_id, &known, op, &mut made).map_err(|e| at(n, e))?;
        }
        let db = sub_map(&txn, &dbs, &db_id).expect("checked above");
        let fields = fields_of(&txn, &db);
        let fields: Vec<Value> = fields
            .as_array()
            .into_iter()
            .flatten()
            .map(|f| json!({"id": f["id"], "name": f["name"], "type": f["type"]}))
            .collect();
        Ok(json!({"dbId": db_id, "applied": ops.len(), "fieldIds": made, "fields": fields}))
    })
}

fn db_op(
    txn: &mut TransactionMut,
    dbs: &MapRef,
    db_id: &str,
    known: &HashSet<String>,
    op: &Value,
    made: &mut Vec<String>,
) -> Result<(), ToolError> {
    let db = sub_map(txn, dbs, db_id).ok_or_else(|| bad("the database cannot be changed"))?;
    let fields = fields_of(txn, &db);
    let row = |id: &str| {
        known
            .contains(id)
            .then_some(())
            .ok_or_else(|| ToolError::NotFound(format!("no row {id:?}")))
    };
    match op["op"].as_str().unwrap_or_default() {
        "set" => {
            for k in ["name", "icon", "tone"] {
                if let Some(v) = op[k].as_str() {
                    if k == "tone" && !TONES.contains(&v) {
                        return Err(bad(format!("tone is one of {}", TONES.join(", "))));
                    }
                    db.insert(txn, k, v);
                }
            }
            if let Some(v) = op["view"].as_str() {
                view_name(v)?;
                db.insert(txn, "view", v);
            }
        }
        "addField" => {
            let f = write::field_json(op)?;
            let id = f["id"].as_str().unwrap_or_default().to_string();
            let ty = f["type"].as_str().unwrap_or_default();
            if ty == "title" {
                return Err(bad("a database has one title field"));
            }
            let a = get_array(txn, &db, "fields");
            let end = a.len(txn);
            let to = op["to"].as_u64().map_or(end, |t| (t as u32).min(end));
            a.insert(txn, to, plain_map(&f));
            if is_computed(ty) || ty == "relation" {
                define(txn, dbs, db_id, &id, op)?;
            }
            made.push(id);
        }
        "updateField" => {
            let f = need_field(&fields, text(op, "field")?)?;
            let fid = f["id"].as_str().unwrap_or_default().to_string();
            if op["formula"].is_string() || !op["relation"].is_null() || op["rollup"].is_object() {
                if f["type"] == "title" {
                    return Err(bad("the title field keeps its type"));
                }
                unpair(txn, dbs, &f);
                define(txn, dbs, db_id, &fid, op)?;
            } else if let Some(ty) = op["type"].as_str() {
                retype(txn, dbs, &db, &f, ty)?;
            }
            let (_, m) =
                field_map(txn, &db, &fid).ok_or_else(|| bad("the field cannot be changed"))?;
            if !op["options"].is_null() {
                let o = options(&op["options"])?;
                m.insert(txn, "options", json_to_any(&json!(o)));
            }
            if let Some(t) = op["description"].as_str() {
                match t.trim() {
                    "" => drop(m.remove(txn, "description")),
                    t => drop(m.insert(txn, "description", t)),
                }
            }
            if let Some(new) = op["name"].as_str().map(str::trim).filter(|t| !t.is_empty()) {
                m.insert(txn, "name", new);
                // Formulas name their fields.
                let old = f["name"].as_str().unwrap_or_default();
                for x in fields.as_array().into_iter().flatten() {
                    let (Some(src), Some(id)) = (x["formula"].as_str(), x["id"].as_str()) else {
                        continue;
                    };
                    let next = oc_formula::rename_prop(src, old, new);
                    if next != src
                        && let Some((_, m)) = field_map(txn, &db, id)
                    {
                        m.insert(txn, "formula", next);
                    }
                }
            }
        }
        "deleteField" => {
            let f = need_field(&fields, text(op, "field")?)?;
            if f["type"] == "title" {
                return Err(bad("the title field stays"));
            }
            unpair(txn, dbs, &f);
            let fid = f["id"].as_str().unwrap_or_default();
            for (_, row) in rows_of(txn, &db) {
                row.remove(txn, fid);
            }
            if let Some((i, _)) = field_map(txn, &db, fid) {
                get_array(txn, &db, "fields").remove(txn, i);
            }
        }
        "moveField" => {
            let f = need_field(&fields, text(op, "field")?)?;
            let to = op["to"]
                .as_u64()
                .ok_or_else(|| bad("to (a position from 0) is required"))?;
            let a = get_array(txn, &db, "fields");
            if let Some((i, _)) = field_map(txn, &db, f["id"].as_str().unwrap_or_default()) {
                a.remove(txn, i);
                let end = a.len(txn);
                a.insert(txn, (to as u32).min(end), plain_map(&f));
            }
        }
        "deleteRows" => {
            let rows = get_map(txn, &db, "rows");
            let order = get_array(txn, &db, "order");
            let notes = get_map(txn, &db, "notes");
            for id in list(op, "rowIds")? {
                row(&id)?;
                for f in fields.as_array().into_iter().flatten() {
                    if f["type"] == "relation"
                        && let Some(r) = sub_map(txn, &rows, &id)
                    {
                        let was = json_at(txn, &r)[f["id"].as_str().unwrap_or_default()].clone();
                        sync_back(txn, dbs, f, &id, &was, &json!([]));
                    }
                }
                rows.remove(txn, &id);
                notes.remove(txn, &id);
                place(txn, &order, &id, None);
            }
        }
        "moveRow" => {
            let id = text(op, "rowId")?;
            row(id)?;
            let order = get_array(txn, &db, "order");
            place(txn, &order, id, None);
            let ids = json_at(txn, &order);
            let ids = ids.as_array().cloned().unwrap_or_default();
            let to = match op["before"].as_str() {
                Some(b) => ids
                    .iter()
                    .position(|x| x == b)
                    .ok_or_else(|| bad(format!("no row {b:?}")))?,
                None => ids.len(),
            };
            place(txn, &order, id, Some(to as u32));
        }
        "setNote" => {
            let id = text(op, "rowId")?;
            row(id)?;
            let notes = get_map(txn, &db, "notes");
            match op["text"].as_str().unwrap_or_default() {
                "" => drop(notes.remove(txn, id)),
                t => drop(notes.insert(txn, id, t)),
            }
        }
        "setView" => {
            let view = text(op, "view")?;
            view_name(view)?;
            let views = get_map(txn, &db, "views");
            let mut p = json_at(txn, &views)[view]
                .as_object()
                .cloned()
                .unwrap_or_default();
            for (k, v) in view_prefs(&fields, &op["prefs"])? {
                if v.is_null() {
                    p.remove(&k);
                } else {
                    p.insert(k, v);
                }
            }
            views.insert(txn, view, json_to_any(&Value::Object(p)));
            if op["show"] == true {
                db.insert(txn, "view", view);
            }
        }
        other => {
            return Err(bad(format!(
                "unknown op {other:?}; use set, addField, updateField, deleteField, moveField, deleteRows, moveRow, setNote or setView"
            )));
        }
    }
    Ok(())
}

fn view_name(v: &str) -> Result<(), ToolError> {
    VIEWS
        .contains(&v)
        .then_some(())
        .ok_or_else(|| bad(format!("view is one of {}", VIEWS.join(", "))))
}

// ---------- boards ----------

/// Shape keys AI may set (docs/15 §4). Anything else would be kept and never drawn.
pub const SHAPE_KEYS: [&str; 23] = [
    "x",
    "y",
    "w",
    "h",
    "pts",
    "fill",
    "stroke",
    "text",
    "size",
    "label",
    "dashed",
    "group",
    "start",
    "end",
    "route",
    "via",
    "src",
    "alt",
    "kind",
    "kindVersion",
    "props",
    "ports",
    "type",
];
const SHAPE_TYPES: [&str; 9] = [
    "sticky", "rect", "ellipse", "diamond", "text", "arrow", "pen", "swatch", "image",
];

/// One shape's keys, checked: known names, numbers where numbers belong, ends that exist.
pub(super) fn check_shape(v: &Value, exists: &dyn Fn(&str) -> bool) -> Result<(), ToolError> {
    let o = v
        .as_object()
        .ok_or_else(|| bad("set must be an object of shape keys"))?;
    for (k, x) in o {
        if !SHAPE_KEYS.contains(&k.as_str()) {
            return Err(bad(format!(
                "unknown shape key {k:?}; known: {}",
                SHAPE_KEYS.join(", ")
            )));
        }
        if x.is_null() {
            continue;
        }
        let ok = match k.as_str() {
            "x" | "y" | "w" | "h" | "size" | "kindVersion" => x.is_number(),
            "text" | "label" | "group" | "alt" | "fill" | "stroke" | "route" | "kind" => {
                x.is_string()
            }
            "type" => x.as_str().is_some_and(|t| SHAPE_TYPES.contains(&t)),
            "src" => x.as_str().is_some_and(oc_model::board::safe_href),
            "dashed" => x.is_boolean(),
            "pts" | "via" => x.as_array().is_some_and(|a| {
                a.iter().all(|p| {
                    p.as_array()
                        .is_some_and(|p| p.len() >= 2 && p.iter().all(Value::is_number))
                })
            }),
            "ports" => x.is_array(),
            _ => x.is_object(),
        };
        if !ok {
            return Err(bad(format!("shape key {k:?} has a wrong value")));
        }
        if (k == "start" || k == "end") && !x["shapeId"].as_str().is_some_and(exists) {
            return Err(ToolError::NotFound(format!(
                "{k}: no shape {}",
                x["shapeId"]
            )));
        }
    }
    Ok(())
}

/// Writes keys of one shape; `null` removes one, `props` merges per property.
pub(super) fn set_shape(txn: &mut TransactionMut, m: &MapRef, v: &Value) {
    for (k, x) in v.as_object().into_iter().flatten() {
        if x.is_null() {
            m.remove(txn, k);
        } else if k == "props" {
            let had = json_at(txn, m)["props"].clone();
            let p = match sub_map(txn, m, "props") {
                Some(p) => p,
                None => m.insert(txn, "props", plain_map(&had)),
            };
            for (pk, pv) in x.as_object().into_iter().flatten() {
                match pv {
                    Value::Null => drop(p.remove(txn, pk)),
                    pv => drop(p.insert(txn, pk.as_str(), json_to_any(pv))),
                }
            }
        } else if k == "start" || k == "end" {
            let mut e = x.clone();
            if e["anchor"].is_null() {
                e["anchor"] = json!("center");
            }
            m.insert(txn, k.as_str(), json_to_any(&e));
        } else {
            m.insert(txn, k.as_str(), json_to_any(x));
        }
    }
}

/// `board_update`: change, move, restyle, reconnect, reorder or delete shapes.
pub fn board_update(doc: &Doc, input: &Value) -> Step {
    let board_id = text(input, "boardId")?.to_string();
    let d = read::doc_json(doc);
    let board = d["boards"]
        .get(&board_id)
        .filter(|b| b.is_object())
        .ok_or_else(|| ToolError::NotFound(format!("no board {board_id:?}")))?;
    let mut ids: HashSet<String> = board["shapes"]
        .as_object()
        .map(|s| s.keys().cloned().collect())
        .unwrap_or_default();
    let ops = changes(input)?;
    let gone: usize = ops
        .iter()
        .filter(|o| o["op"] == "delete")
        .map(|o| o["ids"].as_array().map_or(0, Vec::len))
        .sum();
    if gone > CONFIRM_SHAPES {
        confirm(input, format!("Delete {gone} shapes?"))?;
    }
    change(doc, |s| {
        let mut txn = s.transact_mut();
        let boards = txn.get_or_insert_map(roots::BOARDS);
        let board =
            sub_map(&txn, &boards, &board_id).ok_or_else(|| bad("the board cannot be changed"))?;
        for (n, op) in ops.iter().enumerate() {
            board_op(&mut txn, &board, &mut ids, op).map_err(|e| at(n, e))?;
        }
        Ok(json!({"boardId": board_id, "applied": ops.len(), "shapes": ids.len()}))
    })
}

fn board_op(
    txn: &mut TransactionMut,
    board: &MapRef,
    ids: &mut HashSet<String>,
    op: &Value,
) -> Result<(), ToolError> {
    let shapes = get_map(txn, board, "shapes");
    let known = |ids: &HashSet<String>, id: &str| {
        ids.contains(id)
            .then_some(())
            .ok_or_else(|| ToolError::NotFound(format!("no shape {id:?}")))
    };
    match op["op"].as_str().unwrap_or_default() {
        "update" => {
            let id = text(op, "id")?;
            known(ids, id)?;
            check_shape(&op["set"], &|i| ids.contains(i))?;
            let m = sub_map(txn, &shapes, id).ok_or_else(|| bad("the shape cannot be changed"))?;
            set_shape(txn, &m, &op["set"]);
        }
        "move" => {
            let (dx, dy) = (
                op["dx"].as_f64().unwrap_or(0.0),
                op["dy"].as_f64().unwrap_or(0.0),
            );
            for id in list(op, "ids")? {
                known(ids, &id)?;
                let Some(m) = sub_map(txn, &shapes, &id) else {
                    continue;
                };
                let mut v = json_at(txn, &m);
                for (k, by) in [("x", dx), ("y", dy)] {
                    if let Some(n) = v[k].as_f64() {
                        m.insert(txn, k, n + by);
                    }
                }
                for k in ["pts", "via"] {
                    if v[k].is_array() {
                        write::shift_pts(&mut v[k], dx, dy);
                        m.insert(txn, k, json_to_any(&v[k]));
                    }
                }
            }
        }
        "delete" => {
            let order = get_array(txn, board, "order");
            let gone = list(op, "ids")?;
            for id in &gone {
                known(ids, id)?;
                shapes.remove(txn, id);
                place(txn, &order, id, None);
                ids.remove(id);
            }
            // A connector without the shape it ends at is a loose line: it keeps its place.
            let rest: Vec<(String, Value)> = shapes
                .iter(txn)
                .map(|(k, v)| (k.to_string(), json_at(txn, &v)))
                .collect();
            for (id, v) in rest {
                for end in ["start", "end"] {
                    let to = v[end]["shapeId"].as_str();
                    if to.is_some_and(|t| gone.iter().any(|g| g == t))
                        && let Some(m) = sub_map(txn, &shapes, &id)
                    {
                        m.remove(txn, end);
                    }
                }
            }
        }
        "order" => {
            let order = get_array(txn, board, "order");
            let back = match op["to"].as_str() {
                Some("back") => true,
                Some("front") => false,
                _ => return Err(bad("to is \"front\" or \"back\"")),
            };
            for (i, id) in list(op, "ids")?.into_iter().enumerate() {
                known(ids, &id)?;
                let to = if back { i as u32 } else { u32::MAX };
                place(txn, &order, &id, Some(to));
            }
        }
        "set" => {
            board.insert(txn, "name", text(op, "name")?);
        }
        other => {
            return Err(bad(format!(
                "unknown op {other:?}; use update, move, delete, order or set (new shapes: board_add_shapes)"
            )));
        }
    }
    Ok(())
}

/// The library shapes (`uml:class`, `flowchart:decision`…) with their base type, size and tone,
/// written by `web/packages/board/src/libraries.test.tsx`: `{kind: [base, w, h, tone]}`.
pub fn shape_kinds() -> &'static JsonMap<String, Value> {
    static KINDS: std::sync::LazyLock<JsonMap<String, Value>> = std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!("shape-kinds.json")).expect("generated JSON")
    });
    &KINDS
}

// ---------- the page and its comments ----------

/// `canvas_set`: title, icon, colour and other names of the page.
pub fn canvas_set(doc: &Doc, input: &Value) -> Step {
    let mut set: Vec<(&str, Value)> = Vec::new();
    if let Some(t) = input["title"].as_str() {
        let t = t.split_whitespace().collect::<Vec<_>>().join(" ");
        if t.is_empty() || t.chars().count() > 200 {
            return Err(bad("title is 1 to 200 characters"));
        }
        set.push(("title", json!(t)));
    }
    if let Some(i) = input["icon"].as_str() {
        if i.is_empty()
            || !i
                .bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        {
            return Err(bad("icon is a Lucide icon name, for example \"rocket\""));
        }
        set.push(("icon", json!(i)));
    }
    if let Some(t) = input["tone"].as_str() {
        if !TONES.contains(&t) {
            return Err(bad(format!("tone is one of {}", TONES.join(", "))));
        }
        set.push(("tone", json!(t)));
    }
    if !input["aliases"].is_null() {
        set.push((
            "aliases",
            json!(input["aliases"].as_array().map_or(vec![], |a| {
                a.iter()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && s.len() <= 100)
                    .take(8)
                    .collect()
            })),
        ));
    }
    if set.is_empty() {
        return Err(bad("give a title, icon, tone or aliases"));
    }
    change(doc, |s| {
        let mut txn = s.transact_mut();
        let meta = txn.get_or_insert_map(roots::META);
        for (k, v) in &set {
            meta.insert(&mut txn, *k, json_to_any(v));
        }
        let m = json_at(&txn, &meta);
        Ok(json!({"title": m["title"], "icon": m["icon"], "tone": m["tone"]}))
    })
}

/// `comment_resolve`: closes a thread, or opens it again.
pub fn comment_resolve(doc: &Doc, input: &Value) -> Step {
    let id = text(input, "threadId")?.to_string();
    let on = input["resolved"].as_bool().unwrap_or(true);
    change(doc, |s| {
        let mut txn = s.transact_mut();
        let comments = txn.get_or_insert_map(roots::COMMENTS);
        let t = sub_map(&txn, &comments, &id)
            .ok_or_else(|| ToolError::NotFound(format!("no thread {id:?}")))?;
        t.insert(&mut txn, "resolved", on);
        Ok(json!({"threadId": id, "resolved": on}))
    })
}
