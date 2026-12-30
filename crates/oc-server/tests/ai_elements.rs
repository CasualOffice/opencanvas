// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

//! ADR-092 (docs/45 §4.5a): AI can create, read, change and delete everything a canvas holds.
mod common;

use std::collections::BTreeSet;
use std::sync::Arc;

use common::*;
use oc_server::ai::tools::{CanvasTools, LiveTools, ToolCtx, ToolError, WriteMode, guide};
use oc_server::grant::Role;
use serde_json::{Value, json};

struct T {
    state: oc_server::SharedState,
    peer: Peer,
    tools: Arc<LiveTools>,
    ctx: ToolCtx,
}

async fn start(mode: WriteMode) -> T {
    let (base, _host) = mock_host().await;
    let state = app_ai(&base, room_cfg(), &temp_db(), |h| {
        h.flags
            .insert("live_blocks".into(), toml::Value::Boolean(true));
    })
    .await;
    let mut peer = Peer::join(&state, grant("u_b", Role::Edit)).await;
    peer.settle().await;
    let ctx = ToolCtx {
        host_id: "sample".into(),
        file_id: FILE.into(),
        user: grant("u_ai", Role::Edit),
        origin: "ai:run1".into(),
        mode_default: mode,
        agent: None,
    };
    T {
        tools: LiveTools::new(state.clone()),
        state,
        peer,
        ctx,
    }
}

impl T {
    async fn try_call(&self, name: &str, input: Value) -> Result<Value, ToolError> {
        let v = self.tools.call(&self.ctx, name, input).await?;
        Ok(match v["data"].is_object() {
            true => v["data"].clone(),
            false => v,
        })
    }
    async fn call(&self, name: &str, input: Value) -> Value {
        let out = self.try_call(name, input).await;
        out.unwrap_or_else(|e| panic!("{name}: {e}"))
    }
    async fn refused(&self, name: &str, input: Value) -> String {
        match self.try_call(name, input).await {
            Ok(v) => panic!("{name} was not refused: {v}"),
            Err(e) => e.to_string(),
        }
    }
    /// What the other person's editor holds now.
    async fn seen(&mut self) -> Value {
        self.peer.settle().await;
        json_of(&self.peer.doc)
    }
    async fn write(&self, md: &str) -> Value {
        self.call(
            "canvas_patch",
            json!({"ops": [{"op": "append", "markdown": md}]}),
        )
        .await
    }
}

/// The example blocks of a topic of `canvas_guide`.
fn examples(topic: &str) -> Vec<String> {
    let g = guide(&json!({"topic": topic})).unwrap()["guide"].clone();
    let parts: Vec<&str> = g.as_str().unwrap().split("~~~").collect();
    parts
        .iter()
        .skip(1)
        .step_by(2)
        .map(|s| s.trim_start_matches("json").trim().to_string())
        .collect()
}

fn types(v: &Value, out: &mut BTreeSet<String>) {
    out.extend(v["type"].as_str().map(String::from));
    for k in ["content", "marks"] {
        v[k].as_array()
            .into_iter()
            .flatten()
            .for_each(|c| types(c, out));
    }
}

fn no_ids(v: &Value) -> Value {
    match v {
        Value::Object(o) => o
            .iter()
            .filter(|(k, v)| *k != "blockId" && !v.is_null())
            .map(|(k, v)| (k.clone(), no_ids(v)))
            .filter(|(k, v)| k != "attrs" || v != &json!({}))
            .collect::<serde_json::Map<_, _>>()
            .into(),
        Value::Array(a) => a.iter().map(no_ids).collect(),
        other => other.clone(),
    }
}

#[tokio::test]
async fn the_guides_examples_work_and_what_is_read_can_be_written_back() {
    let mut t = start(WriteMode::Direct).await;
    let sheet = examples("spreadsheets").remove(0);
    let ops: Value = serde_json::from_str(&sheet).expect("the guide's ops are JSON");
    let s = t.call("sheet_write", json!({"ops": ops})).await;
    let db = t
        .call(
            "db_create",
            json!({"name": "Tasks", "fields": [
            {"name": "Status", "type": "status", "options": ["Todo", "Done"]}]}),
        )
        .await;
    let board = t
        .call(
            "board_add_shapes",
            json!({"shapes": [{"kind": "sticky", "text": "Hi"}]}),
        )
        .await;
    let mut md = Vec::new();
    for topic in ["text", "media", "charts"] {
        let ex = examples(topic);
        assert!(!ex.is_empty(), "{topic}");
        md.extend(ex);
    }
    let md = md
        .join("\n\n")
        .replace("sh_…", s["sheetId"].as_str().unwrap())
        .replace("db_…", db["dbId"].as_str().unwrap());
    t.write(&md).await;
    // The ones the guide names in a sentence.
    t.write(
        "```canvas:liveBlock\n{\"fileId\": \"doc_2\", \"title\": \"Prices\"}\n```\n\n\
         ```canvas:blockRef\n{\"fileId\": \"doc_2\", \"refBlockId\": \"b_1\"}\n```\n\n\
         ```canvas:block\n{\"type\": \"extBlock\", \"attrs\": {\"type\": \"acme.box\", \"v\": 1, \"attrs\": {}, \"dataId\": \"x_1\"}, \"data\": {\"n\": 7}}\n```\n\n\
         # Title\n\n- a\n  1. b\n- [ ] c\n\n> q\n\n```sh\nls\n```\n\n---\n\n| A | B |\n|---|---|\n| 1 | **b** _i_ ~~s~~ `c` <u>u</u> [l](https://a.dev) x\\\ny |\n\nline\\\nnext",
    )
    .await;

    let doc = t.seen().await;
    let mut seen = BTreeSet::new();
    doc["content"]
        .as_array()
        .unwrap()
        .iter()
        .for_each(|b| types(b, &mut seen));
    let all = "blockRef blockquote board bold bookmark bulletList callout canvasLink chart code codeBlock column \
        columns database dateMention embed extBlock fileAttachment hardBreak heading highlight horizontalRule image \
        italic link listItem liveBlock mention orderedList paragraph spreadsheet strike table tableCell tableHeader \
        tableRow taskItem taskList text textColor toggle toggleContent toggleSummary underline";
    for ty in all.split_whitespace() {
        assert!(seen.contains(ty), "{ty} was not made; made: {seen:?}");
    }

    // Read, delete everything, write it back: the same page.
    let read = t.call("canvas_read", json!({"format": "annotated"})).await;
    let md = read["markdown"].as_str().unwrap();
    assert_eq!(read["truncated"], false);
    assert!(md.contains("<!-- block:b_") && md.contains("rev:"), "{md}");
    let ids: Vec<&Value> = doc["content"]
        .as_array()
        .unwrap()
        .iter()
        .map(|b| &b["attrs"]["blockId"])
        .collect();
    let mut ops: Vec<Value> = vec![json!({"op": "append", "markdown": md})];
    ops.extend(
        ids.iter()
            .filter(|i| i.is_string())
            .map(|i| json!({"op": "delete", "blockId": i})),
    );
    t.call("canvas_patch", json!({"ops": ops, "confirm": true}))
        .await;
    let again = t.seen().await;
    let full = |d: &Value| -> Vec<Value> {
        let a = d["content"].as_array().unwrap().iter().map(no_ids);
        a.filter(|b| b != &json!({"type": "paragraph"})).collect()
    };
    let (a, b) = (full(&doc), full(&again));
    assert_eq!(a.len(), b.len());
    for (x, y) in a.iter().zip(&b) {
        assert_eq!(x, y);
    }
    assert_eq!(again["ext"]["x_1"]["n"], 7);
    let _ = board;
}

#[tokio::test]
async fn a_block_cannot_point_at_nothing() {
    let mut t = start(WriteMode::Direct).await;
    for (md, why) in [
        (
            "```canvas:database\n{\"dbId\": \"db_x\"}\n```",
            "no database",
        ),
        ("```canvas:board\n{\"boardId\": \"bd_x\"}\n```", "no board"),
        (
            "```canvas:spreadsheet\n{\"sheetId\": \"sh_x\"}\n```",
            "no spreadsheet",
        ),
        (
            "```canvas:chart\n{\"sheetId\": \"sh_x\", \"range\": \"A1:B2\"}\n```",
            "no spreadsheet",
        ),
        (
            "```canvas:embed\n{\"url\": \"https://evil.example/x\"}\n```",
            "cannot be embedded",
        ),
        (
            "<details><summary>x</summary>\n\n```canvas:database\n{\"dbId\": \"db_x\"}\n```\n\n</details>",
            "no database",
        ),
    ] {
        let e = t
            .refused(
                "canvas_patch",
                json!({"ops": [{"op": "append", "markdown": md}]}),
            )
            .await;
        assert!(e.contains(why), "{md}: {e}");
    }
    assert!(
        t.seen().await["content"]
            .as_array()
            .is_none_or(|c| c.len() <= 1)
    );
}

#[tokio::test]
async fn rich_content_for_a_persons_text_waits_as_blocks() {
    let mut t = start(WriteMode::Suggest).await;
    let id = t.write("Theirs").await["blockIds"][0].clone();
    let out = t
        .call(
            "canvas_patch",
            json!({"ops": [{"op": "replace", "blockId": id, "markdown": "> [!TIP]\n> Mine"}]}),
        )
        .await;
    assert_eq!(out["mode"], "suggest");
    let doc = t.seen().await;
    assert!(doc["content"].to_string().contains("Theirs"));
    let all = {
        use yrs::{ReadTxn, Transact, types::ToJson};
        let txn = t.peer.doc.transact();
        oc_model::doc::any_to_json(&txn.get_map("suggestions").unwrap().to_json(&txn))
    };
    let s = all.as_object().unwrap().values().next().unwrap().clone();
    assert_eq!(s["ops"][0]["blocks"][0]["type"], "callout");
}

#[tokio::test]
async fn a_spreadsheet_is_made_read_and_changed_in_a1() {
    let mut t = start(WriteMode::Direct).await;
    let out = t
        .call("sheet_write", json!({"name": "Budget", "ops": [
            {"op": "set", "at": "A1", "values": [["Item", "Cost"], ["Rent", 1200], ["Food", 300.5], ["Total", "=SUM(B2:B3)"]]},
            {"op": "format", "range": "A1:B1", "style": {"bold": true, "fill": "#F3F4F6"}},
            {"op": "layout", "freeze": {"rows": 1}, "widths": {"A": 14}, "hide": ["D", 9]}]}))
        .await;
    let id = out["sheetId"].clone();
    assert_eq!(out["sheets"], json!(["Budget"]));
    assert_eq!(out["errors"], json!([]));
    let r = t.call("sheet_read", json!({"sheetId": id})).await;
    assert_eq!(r["range"], "A1:B4");
    assert_eq!(r["values"][3], json!(["Total", "1500.5"]));
    assert_eq!(r["formulas"], json!({"B4": "=SUM(B2:B3)"}));

    // A row put in above moves the formula; a sort moves whole rows; clearing leaves the style.
    t.call(
        "sheet_write",
        json!({"sheetId": id, "ops": [
        {"op": "insertRows", "at": 3, "count": 1},
        {"op": "set", "at": "A3", "values": [["Fuel", 90]]},
        {"op": "sort", "range": "A2:B4", "by": "B"},
        {"op": "addSheet", "name": "Notes"},
        {"op": "set", "sheet": "Notes", "at": "AB120", "values": "=Budget!B5*2"},
        {"op": "set", "at": "A1", "values": [["", null]]}]}),
    )
    .await;
    let r = t
        .call("sheet_read", json!({"sheetId": id, "range": "A1:B5"}))
        .await;
    assert_eq!(
        r["values"],
        json!([
            ["", "Cost"],
            ["Fuel", "90"],
            ["Food", "300.5"],
            ["Rent", "1200"],
            ["Total", "1590.5"]
        ])
    );
    let r = t
        .call("sheet_read", json!({"sheetId": id, "range": "Notes!AB120"}))
        .await;
    assert_eq!(r["values"], json!([["3181"]]));

    // As the editor stores it.
    let doc = t.seen().await;
    let b = &doc["sheets"][id.as_str().unwrap()];
    let s = &b["sheets"][b["order"][0].as_str().unwrap()];
    let head = format!(
        "{}:{}",
        s["rows"][0].as_str().unwrap(),
        s["cols"][0].as_str().unwrap()
    );
    let style = b["styles"][s["cells"][&head]["s"].as_str().unwrap()]
        .as_str()
        .unwrap();
    assert_eq!(style, r##"{"b":true,"bg":"#f3f4f6"}"##);
    assert_eq!(s["freeze"]["rows"], 1.0);
    assert_eq!(s["widths"][s["cols"][0].as_str().unwrap()], 14.0);
    assert_eq!(s[format!("h:{}", s["cols"][3].as_str().unwrap())], true);

    t.call("sheet_write", json!({"sheetId": id, "ops": [
        {"op": "deleteCols", "at": "B"}, {"op": "deleteRows", "at": 2, "count": 2},
        {"op": "renameSheet", "sheet": "Notes", "name": "Old"}, {"op": "moveSheet", "sheet": "Old", "to": 0}]}))
        .await;
    let r = t
        .call("sheet_read", json!({"sheetId": id, "sheet": "Budget"}))
        .await;
    assert_eq!(r["values"], json!([[""], ["Rent"], ["Total"]]));
    assert_eq!(r["sheets"][0]["name"], "Old");

    // Refused as a whole, naming the change.
    let e = t.refused("sheet_write", json!({"sheetId": id, "ops": [
        {"op": "set", "at": "A1", "values": [["kept out"]]}, {"op": "set", "at": "nowhere", "values": [[1]]}]})).await;
    assert!(e.contains("ops[1]"), "{e}");
    assert!(!t.seen().await.to_string().contains("kept out"));
    let ops = json!([{"op": "deleteSheet", "sheet": "Old"}]);
    let e = t
        .refused("sheet_write", json!({"sheetId": id, "ops": ops}))
        .await;
    assert!(e.starts_with("CONFIRMATION_REQUIRED"), "{e}");
    let out = t
        .call(
            "sheet_write",
            json!({"sheetId": id, "ops": ops, "confirm": true}),
        )
        .await;
    assert_eq!(out["sheets"], json!(["Budget"]));
    let e = t
        .refused(
            "sheet_write",
            json!({"sheetId": id, "ops": [{"op": "set", "at": "A9999999", "values": [[1]]}]}),
        )
        .await;
    assert!(e.contains("at most"), "{e}");
}

#[tokio::test]
async fn a_database_is_changed_in_every_way() {
    let mut t = start(WriteMode::Direct).await;
    let tasks = t.call("db_create", json!({"name": "Tasks", "fields": [
        {"name": "Task", "type": "title"}, {"name": "Points", "type": "number"},
        {"name": "Double", "type": "formula", "formula": "prop(\"Points\") * 2"}],
        "rows": [{"values": {"Task": "a", "Points": 2}}, {"values": {"Task": "b", "Points": 3}}, {"values": {"Task": "c"}}]})).await;
    let goals = t
        .call(
            "db_create",
            json!({"name": "Goals", "fields": [{"name": "Goal", "type": "title"}],
        "rows": [{"values": {"Goal": "Ship"}}]}),
        )
        .await;
    let (tid, gid) = (tasks["dbId"].clone(), goals["dbId"].clone());
    let (r, g) = (tasks["rowIds"].clone(), goals["rowIds"][0].clone());

    let out = t.call("db_update", json!({"dbId": gid, "ops": [
        {"op": "addField", "name": "Tasks", "type": "relation", "relation": {"dbId": tid, "backName": "Goal"}},
        {"op": "addField", "name": "Sum", "type": "rollup", "rollup": {"relation": "Tasks", "field": "Points", "fn": "sum"}},
        {"op": "set", "name": "Big goals", "icon": "target"}]})).await;
    assert_eq!(out["fieldIds"].as_array().unwrap().len(), 2);
    t.call(
        "db_upsert_rows",
        json!({"dbId": gid, "rows": [{"rowId": g, "values": {"Tasks": [r[0], r[1]]}}]}),
    )
    .await;
    let q = t.call("db_query", json!({"dbId": gid})).await;
    let sum = out["fieldIds"][1].as_str().unwrap();
    assert_eq!(q["rows"][0]["values"][sum], 5.0, "{q}");
    // The other side follows, both ways.
    let back = |d: &Value| -> Value {
        let f = d["databases"][tid.as_str().unwrap()]["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["name"] == "Goal")
            .unwrap()["id"]
            .clone();
        d["databases"][tid.as_str().unwrap()]["rows"][r[0].as_str().unwrap()][f.as_str().unwrap()]
            .clone()
    };
    assert_eq!(back(&t.seen().await), json!([g]));
    t.call(
        "db_upsert_rows",
        json!({"dbId": gid, "rows": [{"rowId": g, "values": {"Tasks": [r[1]]}}]}),
    )
    .await;
    assert_eq!(back(&t.seen().await), json!([]));

    // Rename follows into formulas; a type change converts what is there.
    let out = t
        .call(
            "db_update",
            json!({"dbId": tid, "ops": [
        {"op": "updateField", "field": "Points", "name": "Effort", "description": "Days"},
        {"op": "addField", "name": "State", "type": "text", "to": 1},
        {"op": "setNote", "rowId": r[0], "text": "Remember"},
        {"op": "moveRow", "rowId": r[2], "before": r[0]},
        {"op": "deleteRows", "rowIds": [r[1]]}]}),
        )
        .await;
    assert_eq!(out["fields"][1]["name"], "State");
    t.call(
        "db_upsert_rows",
        json!({"dbId": tid, "rows": [{"rowId": r[0], "values": {"State": "Open"}}]}),
    )
    .await;
    t.call("db_update", json!({"dbId": tid, "ops": [
        {"op": "updateField", "field": "State", "type": "status"},
        {"op": "moveField", "field": "State", "to": 9},
        {"op": "setView", "view": "board", "show": true, "prefs": {"group": "State", "hidden": ["Double"],
            "sorts": [{"f": "Effort", "dir": "desc"}], "filters": [{"f": "State", "vals": ["Open"]}]}}]})).await;
    let d = t.call("db_describe", json!({"dbId": tid})).await["databases"][0].clone();
    let field = |n: &str| {
        d["fields"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["name"] == n)
            .unwrap()
            .clone()
    };
    assert_eq!(field("Double")["formula"], "prop(\"Effort\") * 2");
    assert_eq!(field("State")["options"][0]["v"], "Open");
    assert_eq!(
        d["fields"].as_array().unwrap().last().unwrap()["name"],
        "State"
    );
    assert_eq!(d["shownView"], "board");
    let v = &d["viewSettings"]["board"];
    assert_eq!(
        (&v["group"], &v["hidden"][0]),
        (&field("State")["id"], &field("Double")["id"])
    );
    assert_eq!(v["sort"], json!({"f": field("Effort")["id"], "dir": -1}));
    assert_eq!(v["filter"]["vals"], json!(["Open"]));
    let doc = t.seen().await;
    let db = &doc["databases"][tid.as_str().unwrap()];
    assert_eq!(db["order"], json!([r[2], r[0]]));
    assert_eq!(db["notes"][r[0].as_str().unwrap()], "Remember");
    // The deleted row is gone from the goal that listed it.
    let q = t
        .call("db_query", json!({"dbId": gid, "fields": ["Tasks"]}))
        .await;
    assert_eq!(
        q["rows"][0]["values"]
            .as_object()
            .unwrap()
            .values()
            .next()
            .unwrap(),
        &json!([])
    );

    for (ops, why) in [
        (
            json!([{"op": "updateField", "field": "Double", "formula": "prop(\"Nope\")"}]),
            "ops[0]",
        ),
        (
            json!([{"op": "deleteField", "field": "Effort"}]),
            "CONFIRMATION_REQUIRED",
        ),
        (json!([{"op": "deleteRows", "rowIds": ["r_x"]}]), "no row"),
        (
            json!([{"op": "setView", "view": "board", "prefs": {"group": "Nope"}}]),
            "no field",
        ),
    ] {
        let e = t
            .refused("db_update", json!({"dbId": tid, "ops": ops}))
            .await;
        assert!(e.contains(why), "{e}");
    }
    let e = t
        .refused(
            "db_upsert_rows",
            json!({"dbId": tid, "rows": [{"values": {"Double": 4}}]}),
        )
        .await;
    assert!(e.contains("computed"), "{e}");
    t.call(
        "db_update",
        json!({"dbId": gid, "confirm": true, "ops": [{"op": "deleteField", "field": "Tasks"}]}),
    )
    .await;
    let doc = t.seen().await;
    let f = doc["databases"][tid.as_str().unwrap()]["fields"]
        .as_array()
        .unwrap()
        .clone();
    assert_eq!(
        f.iter().find(|f| f["name"] == "Goal").unwrap()["rel"],
        json!({"db": gid})
    );
}

#[tokio::test]
async fn a_board_takes_every_shape_and_every_change() {
    let mut t = start(WriteMode::Direct).await;
    let kinds = oc_server::ai::tools::shape_kinds();
    assert!(kinds.len() > 200);
    let mut shapes: Vec<Value> = ["sticky", "rect", "ellipse", "diamond", "text", "swatch"]
        .iter()
        .map(|k| json!({"kind": k, "ref": k, "text": k}))
        .collect();
    shapes.push(json!({"kind": "image", "set": {"src": "https://a.dev/i.png", "alt": "I"}}));
    shapes.push(json!({"kind": "pen", "set": {"pts": [[0, 0], [5, 9]], "stroke": "accent"}}));
    shapes.push(json!({"kind": "uml:class", "ref": "class", "text": "User"}));
    shapes.push(
        json!({"kind": "arrow", "from": "rect", "to": "class", "text": "has",
        "set": {"route": "elbow", "props": {"startCard": "one", "endCard": "many"}}}),
    );
    let out = t.call("board_add_shapes", json!({"shapes": shapes})).await;
    let id = out["boardId"].clone();
    let refs = &out["shapeIds"];
    let (rect, class, sticky) = (
        refs["rect"].clone(),
        refs["class"].clone(),
        refs["sticky"].clone(),
    );
    let arrow = out["created"].as_array().unwrap().last().unwrap().clone();
    let b = t.call("board_read", json!({"boardId": id})).await;
    assert_eq!(
        (&b["shapes"][0]["x"], &b["shapes"][0]["y"]),
        (&json!(40), &json!(40)),
        "room at the edge"
    );
    // Every library shape can be drawn.
    for part in kinds.keys().collect::<Vec<_>>().chunks(100) {
        let shapes: Vec<Value> = part.iter().map(|k| json!({"kind": k})).collect();
        t.call("board_add_shapes", json!({"shapes": shapes})).await;
    }

    t.call("board_update", json!({"boardId": id, "ops": [
        {"op": "update", "id": class, "set": {"text": "Person", "fill": "blue", "w": 220}},
        {"op": "update", "id": arrow, "set": {"props": {"endCard": "one", "startCard": null}, "text": null}},
        {"op": "move", "ids": [rect], "dx": 10, "dy": -5},
        {"op": "order", "ids": [sticky], "to": "front"},
        {"op": "set", "name": "Domain"}]})).await;
    let b = t.call("board_read", json!({"boardId": id})).await;
    let shape = |i: &Value| {
        b["shapes"]
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["id"] == *i)
            .unwrap()
            .clone()
    };
    assert_eq!(b["name"], "Domain");
    assert_eq!(
        (shape(&class)["kind"].clone(), shape(&class)["text"].clone()),
        (json!("uml:class"), json!("Person"))
    );
    assert_eq!(shape(&arrow)["more"]["props"], json!({"endCard": "one"}));
    assert_eq!(shape(&arrow)["more"]["route"], "elbow");
    assert_eq!(
        b["shapes"].as_array().unwrap().last().unwrap()["id"],
        sticky
    );

    // Deleting a shape leaves its connector loose; the arrow is not half-bound.
    t.call(
        "board_update",
        json!({"boardId": id, "ops": [{"op": "delete", "ids": [rect]}]}),
    )
    .await;
    let doc = t.seen().await;
    let sh = &doc["boards"][id.as_str().unwrap()]["shapes"];
    assert!(sh.get(rect.as_str().unwrap()).is_none());
    let a = &sh[arrow.as_str().unwrap()];
    assert!(a["start"].is_null() && a["end"]["shapeId"] == class, "{a}");

    for (op, why) in [
        (
            json!({"op": "update", "id": class, "set": {"colour": "red"}}),
            "unknown shape key",
        ),
        (
            json!({"op": "update", "id": class, "set": {"x": "far"}}),
            "wrong value",
        ),
        (
            json!({"op": "update", "id": class, "set": {"src": "javascript:alert(1)"}}),
            "wrong value",
        ),
        (
            json!({"op": "update", "id": arrow, "set": {"end": {"shapeId": "s_x"}}}),
            "no shape",
        ),
        (json!({"op": "delete", "ids": ["s_x"]}), "no shape"),
    ] {
        let e = t
            .refused("board_update", json!({"boardId": id, "ops": [op]}))
            .await;
        assert!(e.contains(why), "{e}");
    }

    // A whole diagram.
    let source = json!({"type": "excalidraw", "elements": [
        {"id": "a", "type": "rectangle", "x": 0, "y": 0, "width": 100, "height": 60},
        {"id": "b", "type": "ellipse", "x": 200, "y": 0, "width": 100, "height": 60}]});
    let out = t
        .call(
            "board_add_shapes",
            json!({"source": {"format": "excalidraw", "text": source.to_string()}}),
        )
        .await;
    assert_eq!(out["created"].as_array().unwrap().len(), 2);
    let e = t
        .refused(
            "board_add_shapes",
            json!({"source": {"format": "drawio", "text": "nope"}}),
        )
        .await;
    assert!(e.starts_with("BAD_INPUT"), "{e}");
}

#[tokio::test]
async fn the_page_itself_and_its_comments() {
    let mut t = start(WriteMode::Direct).await;
    t.call(
        "canvas_set",
        json!({"title": "  Launch   plan ", "icon": "rocket", "tone": "blue"}),
    )
    .await;
    let id = t.write("Text").await["blockIds"][0].clone();
    let th = t
        .call("comment_add", json!({"blockId": id, "text": "Why?"}))
        .await["threadId"]
        .clone();
    t.call("comment_resolve", json!({"threadId": th})).await;
    let doc = t.seen().await;
    assert_eq!(
        (
            &doc["meta"]["title"],
            &doc["meta"]["icon"],
            &doc["meta"]["tone"]
        ),
        (&json!("Launch plan"), &json!("rocket"), &json!("blue"))
    );
    assert_eq!(doc["comments"][th.as_str().unwrap()]["resolved"], true);
    t.call(
        "comment_resolve",
        json!({"threadId": th, "resolved": false}),
    )
    .await;
    assert_eq!(
        t.seen().await["comments"][th.as_str().unwrap()]["resolved"],
        false
    );
    assert!(
        t.refused("canvas_set", json!({"tone": "loud"}))
            .await
            .contains("tone is one of")
    );
    assert!(
        t.refused("canvas_set", json!({}))
            .await
            .starts_with("BAD_INPUT")
    );

    // Reading is all a viewer can do; a commenter can resolve.
    let mut c = t.ctx.clone();
    c.user = grant("u_v", Role::Comment);
    assert!(
        t.tools
            .call(&c, "comment_resolve", json!({"threadId": th}))
            .await
            .is_ok()
    );
    for name in ["canvas_set", "db_update", "board_update", "sheet_write"] {
        let e = t
            .tools
            .call(&c, name, json!({"title": "x"}))
            .await
            .unwrap_err();
        assert!(matches!(e, ToolError::Forbidden(_)), "{name}: {e}");
    }
    let _ = &t.state;
}
