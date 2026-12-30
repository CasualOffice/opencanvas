// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

//! `sheet_read` and `sheet_write` (ADR-092): spreadsheets for AI, in A1 as people write it. The
//! block keeps row and column ids (`web/packages/sheet/src/model.ts`), so every address is turned
//! into ids here and back.

use std::collections::BTreeMap;

use oc_sheet::block::{NEW_COLS, NEW_ROWS, book_sheets, style_key, tables};
use oc_sheet::engine::{BookSheet, grid_of};
use oc_sheet::refs::{MemGrid, col_letters, to_a1, to_ids};
use serde_json::{Value, json};
use yrs::{
    Any, Array, Doc, Map, MapPrelim, MapRef, Out, ReadTxn, Transact, TransactionMut, WriteTxn,
};

use oc_model::import::json_to_in;
use oc_model::roots;

use super::ToolError;
use super::data::{TONES, at, bad, change, changes, get_map, json_at, place, text};
use super::read;
use super::write::{self, Step, sub_array, sub_map};

/// Most cells read in one call, and written or formatted in one.
const MAX_READ: usize = 5_000;
const MAX_WRITE: usize = 10_000;
/// The largest grid AI may grow a sheet to.
const MAX_GRID_ROWS: usize = 20_000;
const MAX_GRID_COLS: usize = 500;

/// A rectangle, zero-based and inclusive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub r0: usize,
    pub c0: usize,
    pub r1: usize,
    pub c1: usize,
}

fn cell(s: &str) -> Option<(usize, usize)> {
    let s = s.trim().replace('$', "").to_ascii_uppercase();
    let n = s.bytes().take_while(u8::is_ascii_uppercase).count();
    Some((s[n..].parse::<usize>().ok()?.checked_sub(1)?, col(&s[..n])?))
}

fn col(s: &str) -> Option<usize> {
    let s = s.trim().to_ascii_uppercase();
    if s.is_empty() || s.len() > 3 || !s.bytes().all(|b| b.is_ascii_uppercase()) {
        return None;
    }
    let n = s.bytes().fold(0, |n, b| n * 26 + usize::from(b - b'A') + 1);
    Some(n - 1)
}

fn rect(s: &str) -> Result<Rect, ToolError> {
    let (a, b) = s.split_once(':').unwrap_or((s, s));
    let ((ar, ac), (br, bc)) = cell(a)
        .zip(cell(b))
        .ok_or_else(|| bad(format!("{s:?} is not a cell or a range such as A1:C5")))?;
    Ok(Rect {
        r0: ar.min(br),
        c0: ac.min(bc),
        r1: ar.max(br),
        c1: ac.max(bc),
    })
}

fn pick<'a>(books: &'a [BookSheet], name: Option<&str>) -> Result<&'a BookSheet, ToolError> {
    match name {
        None => books
            .first()
            .ok_or_else(|| bad("the spreadsheet has no sheet")),
        Some(n) => books
            .iter()
            .find(|s| s.id == n)
            .or_else(|| books.iter().find(|s| s.name.eq_ignore_ascii_case(n)))
            .ok_or_else(|| {
                let all: Vec<_> = books.iter().map(|s| s.name.as_str()).collect();
                ToolError::NotFound(format!("no sheet {n:?}; there is {}", all.join(", ")))
            }),
    }
}

/// `Sheet 1!A1:B4` on the named, the given or the first sheet.
pub(super) fn find_range<'a>(
    books: &'a [BookSheet],
    sheet: Option<&str>,
    range: &str,
) -> Result<(&'a BookSheet, Rect), ToolError> {
    let (named, r) = match range.rsplit_once('!') {
        Some((s, r)) => (Some(s.trim().trim_matches('\'')), r),
        None => (None, range),
    };
    Ok((pick(books, named.or(sheet))?, rect(r)?))
}

fn a1(r: usize, c: usize) -> String {
    format!("{}{}", col_letters(c as u32), r + 1)
}

pub fn sheet_read(doc: &Doc, input: &Value) -> Result<Value, ToolError> {
    let d = read::doc_json(doc);
    let Some(id) = input["sheetId"].as_str() else {
        let all = d["sheets"].as_object().into_iter().flatten();
        let list: Vec<Value> = all
            .map(|(id, b)| {
                let sheets: Vec<_> = book_sheets(b).into_iter().map(|s| s.name).collect();
                json!({"sheetId": id, "sheets": sheets})
            })
            .collect();
        return Ok(read::wrap(json!({"spreadsheets": list})));
    };
    let block = d["sheets"]
        .get(id)
        .filter(|b| b.is_object())
        .ok_or_else(|| ToolError::NotFound(format!("no spreadsheet {id:?}")))?;
    let books = book_sheets(block);
    let (book, asked) = match input["range"].as_str() {
        Some(r) => find_range(&books, input["sheet"].as_str(), r).map(|(b, r)| (b, Some(r)))?,
        None => (pick(&books, input["sheet"].as_str())?, None),
    };
    let shown = tables(block);
    let used: Vec<Value> = shown
        .iter()
        .map(|t| {
            let w = t.rows.first().map_or(0, Vec::len);
            let used =
                (!t.rows.is_empty()).then(|| format!("A1:{}", a1(t.rows.len() - 1, w.max(1) - 1)));
            json!({"id": t.id, "name": t.name, "used": used})
        })
        .collect();
    let empty = vec![];
    let rows = shown
        .iter()
        .find(|t| t.id == book.id)
        .map_or(&empty, |t| &t.rows);
    let r = asked.unwrap_or(Rect {
        r0: 0,
        c0: 0,
        r1: rows.len().max(1) - 1,
        c1: rows.first().map_or(0, Vec::len).max(1) - 1,
    });
    let w = r.c1 - r.c0 + 1;
    if w > MAX_READ {
        return Err(bad(format!("at most {MAX_READ} cells at a time")));
    }
    // A long sheet is read in parts: `next` is where to go on.
    let last = r.r1.min(r.r0 + MAX_READ / w - 1);
    let values: Vec<Vec<&str>> = (r.r0..=last)
        .map(|i| {
            let row = rows.get(i);
            (r.c0..=r.c1)
                .map(|j| row.and_then(|x| x.get(j)).map_or("", String::as_str))
                .collect()
        })
        .collect();
    let grid = grid_of(&books);
    let place = |ids: &[String]| -> BTreeMap<String, usize> {
        ids.iter()
            .enumerate()
            .map(|(i, id)| (id.clone(), i))
            .collect()
    };
    let (ri, ci) = (place(&book.rows), place(&book.cols));
    let mut formulas = serde_json::Map::new();
    for (row, c, typed) in &book.cells {
        if let (Some(&i), Some(&j)) = (ri.get(row), ci.get(c))
            && typed.starts_with('=')
            && (r.r0..=last).contains(&i)
            && (r.c0..=r.c1).contains(&j)
        {
            formulas.insert(a1(i, j), json!(to_a1(typed, &book.id, &grid)));
        }
    }
    let mut out = json!({"sheetId": id, "sheets": used, "sheet": book.name,
        "range": format!("{}:{}", a1(r.r0, r.c0), a1(last, r.c1)), "values": values, "formulas": formulas});
    if last < r.r1 {
        out["next"] = json!(format!("{}:{}", a1(last + 1, r.c0), a1(r.r1, r.c1)));
    }
    Ok(read::wrap(out))
}

/// A row or column id: short and random, without the signs stored references use.
fn grid_id() -> String {
    ulid::Ulid::new().to_string()[14..].to_lowercase()
}

fn new_sheet(name: &str) -> Value {
    let ids = |n: usize| (0..n).map(|_| grid_id()).collect::<Vec<_>>();
    json!({"name": name, "rows": ids(NEW_ROWS), "cols": ids(NEW_COLS), "cells": {},
        "widths": {}, "heights": {}, "freeze": {}})
}

fn sheet_name(n: &str, books: &[BookSheet]) -> Result<String, ToolError> {
    let n = n.trim();
    if n.is_empty() || n.chars().count() > 31 || n.contains(['[', ']', ':', '*', '?', '/', '\\']) {
        return Err(bad(format!(
            "{n:?} cannot name a sheet: 1 to 31 characters, none of [ ] : * ? / \\"
        )));
    }
    if books.iter().any(|s| s.name.eq_ignore_ascii_case(n)) {
        return Err(bad(format!("there is a sheet named {n:?} already")));
    }
    Ok(n.to_string())
}

/// `sheet_write`: makes a spreadsheet when there is no `sheetId`, then applies the changes in
/// order, all or none.
pub fn sheet_write(doc: &Doc, input: &Value) -> Step {
    let empty = vec![];
    let ops = match (&input["ops"], input["sheetId"].as_str()) {
        (Value::Null, None) => &empty,
        _ => changes(input)?,
    };
    if ops.iter().any(|o| o["op"] == "deleteSheet") && input["confirm"] != true {
        return Err(ToolError::ConfirmationRequired(
            "Delete the sheet and everything in it? Repeat the call with \"confirm\": true.".into(),
        ));
    }
    change(doc, |s| {
        let (id, block_id) = match input["sheetId"].as_str() {
            Some(id) => (id.to_string(), Value::Null),
            None => {
                let id = write::new_id("sh");
                let node = json!({"type": oc_model::export::SHEET_NODE, "attrs": {"sheetId": id}});
                let block = write::insert_block(s, input, node)?;
                let first = grid_id();
                let name = sheet_name(input["name"].as_str().unwrap_or("Sheet1"), &[])?;
                let body = json!({"order": [first], "sheets": {first.as_str(): new_sheet(&name)}, "styles": {}});
                let mut txn = s.transact_mut();
                let root = txn.get_or_insert_map(roots::SHEETS);
                root.insert(&mut txn, id.as_str(), json_to_in("", &body));
                (id, json!(block))
            }
        };
        let mut txn = s.transact_mut();
        let root = txn.get_or_insert_map(roots::SHEETS);
        let block = sub_map(&txn, &root, &id)
            .ok_or_else(|| ToolError::NotFound(format!("no spreadsheet {id:?}")))?;
        let mut w = Book {
            block,
            books: vec![],
            grid: MemGrid::default(),
            budget: MAX_WRITE,
        };
        w.reload(&txn);
        for (n, op) in ops.iter().enumerate() {
            w.apply(&mut txn, op).map_err(|e| at(n, e))?;
        }
        let names: Vec<_> = w.books.iter().map(|b| b.name.clone()).collect();
        let json = json_at(&txn, &w.block);
        drop(txn);
        // Formula errors are values: the caller is told about the ones it can see now.
        let mut errors = Vec::new();
        for t in tables(&json) {
            for (i, row) in t.rows.iter().enumerate() {
                for (j, v) in row.iter().enumerate() {
                    if v.starts_with('#') && v.ends_with(['!', '?', 'A']) && errors.len() < 20 {
                        errors
                            .push(json!({"cell": format!("{}!{}", t.name, a1(i, j)), "value": v}));
                    }
                }
            }
        }
        Ok(
            json!({"sheetId": id, "blockId": block_id, "sheets": names, "applied": ops.len(), "errors": errors}),
        )
    })
}

struct Book {
    block: MapRef,
    /// The sheets' rows, columns and names, as they are after the last change (no cells).
    books: Vec<BookSheet>,
    grid: MemGrid,
    /// Cells this call may still touch.
    budget: usize,
}

impl Book {
    fn reload<T: ReadTxn>(&mut self, txn: &T) {
        let order = sub_array(txn, &self.block, "order").map(|a| json_at(txn, &a));
        let sheets = sub_map(txn, &self.block, "sheets");
        let list = |m: &MapRef, k: &str| -> Vec<String> {
            let v = sub_array(txn, m, k)
                .map(|a| json_at(txn, &a))
                .unwrap_or_default();
            serde_json::from_value(v).unwrap_or_default()
        };
        self.books = order
            .as_ref()
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|id| {
                let m = sub_map(txn, sheets.as_ref()?, id.as_str()?)?;
                let name = match m.get(txn, "name") {
                    Some(Out::Any(Any::String(s))) => s.to_string(),
                    _ => String::new(),
                };
                Some(BookSheet {
                    id: id.as_str()?.to_string(),
                    name,
                    rows: list(&m, "rows"),
                    cols: list(&m, "cols"),
                    cells: vec![],
                })
            })
            .collect();
        self.grid = grid_of(&self.books);
    }

    fn sheet<T: ReadTxn>(&self, txn: &T, id: &str) -> Result<MapRef, ToolError> {
        sub_map(txn, &self.block, "sheets")
            .and_then(|s| sub_map(txn, &s, id))
            .ok_or_else(|| bad("the sheet cannot be changed"))
    }

    fn spend(&mut self, r: Rect) -> Result<(), ToolError> {
        let n = (r.r1 - r.r0 + 1).saturating_mul(r.c1 - r.c0 + 1);
        self.budget = self
            .budget
            .checked_sub(n)
            .ok_or_else(|| bad(format!("at most {MAX_WRITE} cells per call")))?;
        Ok(())
    }

    /// Adds rows and columns until the grid holds `r`.
    fn grow(&mut self, txn: &mut TransactionMut, id: &str, r: Rect) -> Result<(), ToolError> {
        if r.r1 >= MAX_GRID_ROWS || r.c1 >= MAX_GRID_COLS {
            return Err(bad(format!(
                "a sheet written here has at most {MAX_GRID_ROWS} rows and {MAX_GRID_COLS} columns"
            )));
        }
        let m = self.sheet(txn, id)?;
        let mut grew = false;
        for (key, want) in [("rows", r.r1 + 1), ("cols", r.c1 + 1)] {
            let a = sub_array(txn, &m, key).ok_or_else(|| bad("the sheet cannot be changed"))?;
            for _ in a.len(txn) as usize..want {
                a.push_back(txn, Any::from(grid_id()));
                grew = true;
            }
        }
        if grew {
            self.reload(txn);
        }
        Ok(())
    }

    /// The sheet and rectangle an op is about, grown to hold it.
    fn target(
        &mut self,
        txn: &mut TransactionMut,
        op: &Value,
        key: &str,
    ) -> Result<(String, Rect), ToolError> {
        let (b, r) = find_range(&self.books, op["sheet"].as_str(), text(op, key)?)?;
        let id = b.id.clone();
        self.grow(txn, &id, r)?;
        Ok((id, r))
    }

    fn ids(&self, id: &str, r: usize, c: usize) -> (String, String) {
        let b = self.books.iter().find(|b| b.id == id);
        let part = |v: Option<&Vec<String>>, i: usize| {
            v.and_then(|v| v.get(i)).cloned().unwrap_or_default()
        };
        (part(b.map(|b| &b.rows), r), part(b.map(|b| &b.cols), c))
    }

    fn apply(&mut self, txn: &mut TransactionMut, op: &Value) -> Result<(), ToolError> {
        let name = op["op"].as_str().unwrap_or_default();
        match name {
            "set" => self.set(txn, op),
            "format" => self.format(txn, op),
            "insertRows" | "insertCols" | "deleteRows" | "deleteCols" => self.lines(txn, op, name),
            "sort" => self.sort(txn, op),
            "addSheet" => {
                let n = sheet_name(text(op, "name")?, &self.books)?;
                let id = grid_id();
                let sheets = get_map(txn, &self.block, "sheets");
                sheets.insert(txn, id.as_str(), json_to_in("", &new_sheet(&n)));
                if let Some(o) = sub_array(txn, &self.block, "order") {
                    o.push_back(txn, Any::from(id));
                }
                self.reload(txn);
                Ok(())
            }
            "renameSheet" => {
                let id = pick(&self.books, Some(text(op, "sheet")?))?.id.clone();
                let others: Vec<_> = self.books.iter().filter(|b| b.id != id).cloned().collect();
                let n = sheet_name(text(op, "name")?, &others)?;
                self.sheet(txn, &id)?.insert(txn, "name", n);
                self.reload(txn);
                Ok(())
            }
            "deleteSheet" | "moveSheet" => {
                let id = pick(&self.books, Some(text(op, "sheet")?))?.id.clone();
                let order = sub_array(txn, &self.block, "order")
                    .ok_or_else(|| bad("the spreadsheet cannot be changed"))?;
                if name == "moveSheet" {
                    let to = op["to"]
                        .as_u64()
                        .ok_or_else(|| bad("to (a position from 0) is required"))?;
                    place(txn, &order, &id, Some(to.min(1_000) as u32));
                } else {
                    if self.books.len() < 2 {
                        return Err(bad("a spreadsheet keeps one sheet"));
                    }
                    place(txn, &order, &id, None);
                    get_map(txn, &self.block, "sheets").remove(txn, &id);
                }
                self.reload(txn);
                Ok(())
            }
            "layout" => self.layout(txn, op),
            "merge" | "unmerge" => {
                let (id, r) = self.target(txn, op, "range")?;
                let m = self.sheet(txn, &id)?;
                let (a, b) = (self.ids(&id, r.r0, r.c0), self.ids(&id, r.r1, r.c1));
                let key = format!("m:{}:{}", a.0, a.1);
                if name == "merge" {
                    m.insert(txn, key.as_str(), format!("{}:{}", b.0, b.1));
                } else {
                    m.remove(txn, &key);
                }
                Ok(())
            }
            "filter" => {
                if op["range"].is_null() {
                    let id = pick(&self.books, op["sheet"].as_str())?.id.clone();
                    self.sheet(txn, &id)?.remove(txn, "filter");
                    return Ok(());
                }
                let (id, r) = self.target(txn, op, "range")?;
                let cols: Vec<_> = (r.c0..=r.c1).map(|c| self.ids(&id, r.r0, c).1).collect();
                let f = json!({"row": self.ids(&id, r.r0, r.c0).0, "cols": cols, "hide": {}});
                self.sheet(txn, &id)?.insert(txn, "filter", f.to_string());
                Ok(())
            }
            other => Err(bad(format!(
                "unknown op {other:?}; use set, format, insertRows, insertCols, deleteRows, deleteCols, sort, merge, unmerge, filter, layout, addSheet, renameSheet, moveSheet or deleteSheet"
            ))),
        }
    }

    /// `{op: "set", at: "A1", values: [[…]]}`: rows of values; `null` leaves a cell, `""` clears it.
    fn set(&mut self, txn: &mut TransactionMut, op: &Value) -> Result<(), ToolError> {
        let rows: Vec<Vec<Value>> = match &op["values"] {
            Value::Array(a) if a.iter().all(Value::is_array) => {
                a.iter().filter_map(|r| r.as_array().cloned()).collect()
            }
            Value::Array(a) => vec![a.clone()],
            Value::Null => return Err(bad("values is required: a list of rows")),
            one => vec![vec![one.clone()]],
        };
        let w = rows.iter().map(Vec::len).max().unwrap_or(0);
        if w == 0 {
            return Err(bad("values is empty"));
        }
        let (b, start) = find_range(&self.books, op["sheet"].as_str(), text(op, "at")?)?;
        let id = b.id.clone();
        let r = Rect {
            r1: start.r0 + rows.len() - 1,
            c1: start.c0 + w - 1,
            ..start
        };
        self.spend(r)?;
        self.grow(txn, &id, r)?;
        let cells = get_map(txn, &self.sheet(txn, &id)?, "cells");
        for (i, row) in rows.iter().enumerate() {
            for (j, v) in row.iter().enumerate() {
                let typed = match v {
                    Value::Null => continue,
                    Value::String(s) => s.clone(),
                    Value::Bool(b) => b.to_string().to_uppercase(),
                    Value::Number(n) => n.to_string(),
                    _ => return Err(bad("a value is text, a number, true, false or null")),
                };
                let (rid, cid) = self.ids(&id, r.r0 + i, r.c0 + j);
                let key = format!("{rid}:{cid}");
                let had = sub_map(txn, &cells, &key);
                if typed.is_empty() {
                    match had {
                        Some(c) if c.contains_key(txn, "s") => drop(c.remove(txn, "in")),
                        _ => drop(cells.remove(txn, &key)),
                    }
                    continue;
                }
                let stored = to_ids(&typed, &id, &self.grid);
                let c = match had {
                    Some(c) => c,
                    None => cells.insert(txn, key.as_str(), MapPrelim::default()),
                };
                c.insert(txn, "in", stored);
            }
        }
        Ok(())
    }

    /// `{op: "format", range, style}`: merged into what the cells have; `null` or `false` removes.
    fn format(&mut self, txn: &mut TransactionMut, op: &Value) -> Result<(), ToolError> {
        let patch = style(&op["style"])?;
        let (id, r) = self.target(txn, op, "range")?;
        self.spend(r)?;
        let cells = get_map(txn, &self.sheet(txn, &id)?, "cells");
        let styles = get_map(txn, &self.block, "styles");
        for i in r.r0..=r.r1 {
            for j in r.c0..=r.c1 {
                let (rid, cid) = self.ids(&id, i, j);
                let key = format!("{rid}:{cid}");
                let had = sub_map(txn, &cells, &key);
                let old = had
                    .as_ref()
                    .map(|c| json_at(txn, c)["s"].clone())
                    .unwrap_or_default();
                let old = old.as_str().and_then(|k| match styles.get(txn, k) {
                    Some(Out::Any(Any::String(s))) => serde_json::from_str::<Value>(&s).ok(),
                    _ => None,
                });
                // Sorted by key, as the editor writes it, so equal styles share one entry.
                let mut next: BTreeMap<String, Value> = old
                    .and_then(|o| serde_json::from_value(o).ok())
                    .unwrap_or_default();
                for (k, v) in &patch {
                    if v.is_null() || v == &json!(false) {
                        next.remove(*k);
                    } else {
                        next.insert(k.to_string(), v.clone());
                    }
                }
                if next.is_empty() {
                    if let Some(c) = had {
                        c.remove(txn, "s");
                        if !c.contains_key(txn, "in") {
                            cells.remove(txn, &key);
                        }
                    }
                    continue;
                }
                let body = serde_json::to_string(&next).unwrap_or_default();
                let sk = style_key(&body);
                if !styles.contains_key(txn, &sk) {
                    styles.insert(txn, sk.as_str(), body);
                }
                let c = match had {
                    Some(c) => c,
                    None => cells.insert(txn, key.as_str(), MapPrelim::default()),
                };
                c.insert(txn, "s", sk);
            }
        }
        Ok(())
    }

    /// Rows or columns put in before `at`, or taken out from it: `at` is a row number or a
    /// column's letters.
    fn lines(&mut self, txn: &mut TransactionMut, op: &Value, name: &str) -> Result<(), ToolError> {
        let id = pick(&self.books, op["sheet"].as_str())?.id.clone();
        let rows = name.ends_with("Rows");
        let at = line(&op["at"], rows)?;
        let n = op["count"].as_u64().unwrap_or(1).clamp(1, 1_000) as usize;
        let m = self.sheet(txn, &id)?;
        let a = sub_array(txn, &m, if rows { "rows" } else { "cols" })
            .ok_or_else(|| bad("the sheet cannot be changed"))?;
        let len = a.len(txn) as usize;
        if at > len {
            return Err(bad("at is outside the sheet"));
        }
        if name.starts_with("insert") {
            if len + n > if rows { MAX_GRID_ROWS } else { MAX_GRID_COLS } {
                return Err(bad("the sheet would grow too large"));
            }
            for i in 0..n {
                a.insert(txn, (at + i) as u32, Any::from(grid_id()));
            }
        } else {
            let n = n.min(len - at).min(len - 1);
            let gone: Vec<Value> = json_at(txn, &a)
                .as_array()
                .into_iter()
                .flatten()
                .skip(at)
                .take(n)
                .cloned()
                .collect();
            a.remove_range(txn, at as u32, n as u32);
            let cells = get_map(txn, &m, "cells");
            let keys: Vec<String> = cells.keys(txn).map(str::to_string).collect();
            for k in keys {
                let Some((r, c)) = k.split_once(':') else {
                    continue;
                };
                if gone.iter().any(|g| g == if rows { r } else { c }) {
                    cells.remove(txn, &k);
                }
            }
        }
        self.reload(txn);
        Ok(())
    }

    /// `{op: "sort", range, by: "B", dir}`: whole rows move, so formulas follow them.
    fn sort(&mut self, txn: &mut TransactionMut, op: &Value) -> Result<(), ToolError> {
        let (id, r) = self.target(txn, op, "range")?;
        let by = line(&op["by"], false)?;
        self.spend(r)?;
        let shown = tables(&json_at(txn, &self.block));
        let rows = shown
            .into_iter()
            .find(|t| t.id == id)
            .map(|t| t.rows)
            .unwrap_or_default();
        let value = |i: usize| {
            rows.get(i)
                .and_then(|x| x.get(by))
                .cloned()
                .unwrap_or_default()
        };
        let mut order: Vec<usize> = (r.r0..=r.r1).collect();
        let down = op["dir"] == "desc" || op["dir"] == -1;
        order.sort_by(|a, b| {
            let (x, y) = (value(*a), value(*b));
            // Empty cells stay last either way.
            let empty = x.is_empty().cmp(&y.is_empty());
            let o = match (
                oc_model::chart::parse_num(&x),
                oc_model::chart::parse_num(&y),
            ) {
                (Some(x), Some(y)) => x.total_cmp(&y),
                (Some(_), None) => std::cmp::Ordering::Less,
                (None, Some(_)) => std::cmp::Ordering::Greater,
                _ => x.to_lowercase().cmp(&y.to_lowercase()),
            };
            empty.then(if down { o.reverse() } else { o })
        });
        let ids: Vec<String> = order.iter().map(|i| self.ids(&id, *i, 0).0).collect();
        // Formulas of the sorted rows move with them; every other one keeps the cells it names
        // (a total below the range still adds up the whole range), as in Excel.
        let moved: std::collections::HashSet<&str> = ids.iter().map(String::as_str).collect();
        let mut outside = Vec::new();
        for b in book_sheets(&json_at(txn, &self.block)) {
            for (row, c, typed) in b.cells {
                if typed.starts_with('=') && !(b.id == id && moved.contains(row.as_str())) {
                    let shown = to_a1(&typed, &b.id, &self.grid);
                    outside.push((b.id.clone(), format!("{row}:{c}"), typed, shown));
                }
            }
        }
        let a = sub_array(txn, &self.sheet(txn, &id)?, "rows")
            .ok_or_else(|| bad("the sheet cannot be changed"))?;
        a.remove_range(txn, r.r0 as u32, ids.len() as u32);
        for (i, rid) in ids.into_iter().enumerate() {
            a.insert(txn, (r.r0 + i) as u32, Any::from(rid));
        }
        self.reload(txn);
        for (sheet, key, was, shown) in outside {
            let next = to_ids(&shown, &sheet, &self.grid);
            let cells = get_map(txn, &self.sheet(txn, &sheet)?, "cells");
            if next != was
                && let Some(c) = sub_map(txn, &cells, &key)
            {
                c.insert(txn, "in", next);
            }
        }
        Ok(())
    }

    /// `{op: "layout", freeze: {rows, cols}, widths: {"A": 12}, heights: {"1": 3}, hide, show, tone}`.
    fn layout(&mut self, txn: &mut TransactionMut, op: &Value) -> Result<(), ToolError> {
        let id = pick(&self.books, op["sheet"].as_str())?.id.clone();
        let m = self.sheet(txn, &id)?;
        let line_id = |b: &Self, key: &Value| -> Result<String, ToolError> {
            let rows = key.is_number() || key.as_str().is_some_and(|s| s.parse::<usize>().is_ok());
            let i = line(key, rows)?;
            let (r, c) = if rows {
                b.ids(&id, i, 0)
            } else {
                b.ids(&id, 0, i)
            };
            Some(if rows { r } else { c })
                .filter(|s| !s.is_empty())
                .ok_or_else(|| bad(format!("{key} is outside the sheet")))
        };
        if op["freeze"].is_object() {
            let f = get_map(txn, &m, "freeze");
            for k in ["rows", "cols"] {
                match op["freeze"][k].as_u64().unwrap_or(0) {
                    0 => drop(f.remove(txn, k)),
                    n => drop(f.insert(txn, k, n.min(100) as f64)),
                }
            }
        }
        for key in ["widths", "heights"] {
            let sizes = get_map(txn, &m, key);
            for (k, v) in op[key].as_object().into_iter().flatten() {
                let line = line_id(self, &json!(k))?;
                match v.as_f64() {
                    Some(rem) if (1.0..=60.0).contains(&rem) => drop(sizes.insert(txn, line, rem)),
                    Some(_) => return Err(bad("a size is 1 to 60 rem")),
                    None => drop(sizes.remove(txn, &line)),
                }
            }
        }
        for (key, hide) in [("hide", true), ("show", false)] {
            for k in op[key].as_array().into_iter().flatten() {
                let k = format!("h:{}", line_id(self, k)?);
                if hide {
                    m.insert(txn, k.as_str(), true);
                } else {
                    m.remove(txn, &k);
                }
            }
        }
        match op["tone"].as_str() {
            Some(t) if TONES.contains(&t) => drop(m.insert(txn, "color", t)),
            Some(_) => return Err(bad(format!("tone is one of {}", TONES.join(", ")))),
            None => {}
        }
        Ok(())
    }
}

/// A row by number (`3` or `"3"`) or a column by letters, zero-based.
fn line(v: &Value, row: bool) -> Result<usize, ToolError> {
    let text = v
        .as_str()
        .map(str::to_string)
        .unwrap_or_else(|| v.to_string());
    if row {
        text.parse::<usize>().ok().and_then(|n| n.checked_sub(1))
    } else {
        col(&text)
    }
    .ok_or_else(|| {
        bad(format!(
            "{v} is not a {}",
            if row {
                "row number"
            } else {
                "column such as \"B\""
            }
        ))
    })
}

/// A cell style in the editor's short keys, from those or from plain words.
fn style(v: &Value) -> Result<Vec<(&'static str, Value)>, ToolError> {
    let o = v
        .as_object()
        .ok_or_else(|| bad("style must be an object"))?;
    let mut out = Vec::new();
    for (k, x) in o {
        let key = match k.as_str() {
            "bold" | "b" => "b",
            "italic" | "i" => "i",
            "strike" | "st" => "st",
            "color" | "fg" => "fg",
            "fill" | "bg" => "bg",
            "align" | "al" => "al",
            "number" | "nf" => "nf",
            "decimals" | "dp" => "dp",
            _ => {
                return Err(bad(format!(
                    "unknown style {k:?}; use bold, italic, strike, color, fill, align, number, decimals"
                )));
            }
        };
        let wrong = || bad(format!("style {k:?}: {x} is not a value it takes"));
        let val = match (key, x) {
            (_, Value::Null) => Value::Null,
            ("b" | "i" | "st", Value::Bool(_)) => x.clone(),
            ("fg" | "bg", Value::String(c)) => {
                let hex = c.strip_prefix('#').is_some_and(|h| {
                    [3, 6].contains(&h.len()) && h.bytes().all(|b| b.is_ascii_hexdigit())
                });
                hex.then(|| json!(c.to_lowercase())).ok_or_else(wrong)?
            }
            ("al", Value::String(a)) => match a.as_str() {
                "left" | "l" => json!("l"),
                "center" | "c" => json!("c"),
                "right" | "r" => json!("r"),
                _ => return Err(wrong()),
            },
            ("nf", Value::String(f)) => match f.as_str() {
                "number" | "num" => json!("num"),
                "percent" | "pct" => json!("pct"),
                "currency" | "cur" => json!("cur"),
                "date" => json!("date"),
                "scientific" | "sci" => json!("sci"),
                "plain" => Value::Null,
                _ => return Err(wrong()),
            },
            ("dp", Value::Number(n)) if n.as_u64().is_some_and(|n| n <= 10) => x.clone(),
            _ => return Err(wrong()),
        };
        out.push((key, val));
    }
    Ok(out)
}
