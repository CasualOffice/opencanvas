// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

//! Agent pages (docs/45): a page written over MCP while a person watches, what the agent may
//! change without asking, Stop, Keep, Undo all, and agents with their own account.
mod common;

use common::*;
use jsonwebtoken::{Algorithm, EncodingKey, Header, encode};
use oc_server::grant::room_id;
use oc_server::grant::{Grant, Role};
use serde_json::{Value, json};
use yrs::types::xml::{XmlFragment, XmlOut};
use yrs::{ReadTxn, Text, Transact};

const PUBLIC: &str = "https://oc.example";
const ALL: &str = "canvas:read canvas:comment canvas:write canvas:create";

fn mcp_on(h: &mut oc_server::hosts::HostConfig) {
    h.ai.insert("mcp".into(), toml::Value::Boolean(true));
    h.ai.insert("mcp_audience".into(), toml::Value::String(PUBLIC.into()));
    // The default, as in production: changes to existing text are suggestions.
}

fn token(sub: &str, scope: &str, f: impl FnOnce(&mut Value)) -> String {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let mut c = json!({"iss": "sample", "aud": format!("{PUBLIC}/mcp/sample"), "sub": sub,
        "name": "Priya", "exp": now + 600, "scope": scope, "role": "edit",
        "client_id": "claude-1", "client_name": "Claude"});
    f(&mut c);
    encode(
        &Header::new(Algorithm::HS256),
        &c,
        &EncodingKey::from_secret(SECRET.as_bytes()).unwrap(),
    )
    .unwrap()
}

struct T {
    addr: String,
    state: oc_server::SharedState,
    host: Shared,
    base: String,
    db: std::path::PathBuf,
}

async fn start() -> T {
    start_with(mcp_on).await
}

async fn start_with(host_cfg: fn(&mut oc_server::hosts::HostConfig)) -> T {
    let (base, host) = mock_host().await;
    host.lock().unwrap().access = Some(Default::default());
    let db = temp_db();
    let state = app_ai(&base, room_cfg(), &db, host_cfg).await;
    let addr = serve_state(state.clone()).await;
    T {
        addr,
        state,
        host,
        base,
        db,
    }
}

async fn rpc(addr: &str, tok: &str, method: &str, params: Value) -> reqwest::Response {
    reqwest::Client::new()
        .post(format!("http://{addr}/mcp/sample"))
        .header("MCP-Protocol-Version", "2025-11-25")
        .bearer_auth(tok)
        .json(&json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}))
        .send()
        .await
        .unwrap()
}

/// `tools/call`: the answer, or `Err(text)` for a tool error.
async fn call(addr: &str, tok: &str, name: &str, args: Value) -> Result<Value, String> {
    let res = rpc(
        addr,
        tok,
        "tools/call",
        json!({"name": name, "arguments": args}),
    )
    .await;
    assert_eq!(res.status(), 200);
    let v: Value = res.json().await.unwrap();
    assert!(v.get("error").is_none(), "{v}");
    let r = &v["result"];
    if r["isError"] == true {
        return Err(r["content"][0]["text"].as_str().unwrap().to_string());
    }
    let s = &r["structuredContent"];
    Ok(if s["data"].is_object() {
        s["data"].clone()
    } else {
        s.clone()
    })
}

async fn tools(addr: &str, tok: &str) -> Vec<Value> {
    let v: Value = rpc(addr, tok, "tools/list", json!({}))
        .await
        .json()
        .await
        .unwrap();
    v["result"]["tools"].as_array().unwrap().clone()
}

fn on(file: &str, user: &str, role: Role) -> Grant {
    let mut g = grant(user, role);
    g.file.id = file.into();
    g.room = room_id("sample", file);
    g
}

async fn open(t: &T, file: &str, user: &str) -> Peer {
    let mut p = Peer::join(&t.state, on(file, user, Role::Edit)).await;
    until(&mut p, |p| !seen(p).is_empty()).await;
    p
}

/// The latest presence of the agent, as this browser sees it.
/// Waits for `done` (a busy machine can be slower than `settle`'s quiet time); the caller asserts.
async fn until(p: &mut Peer, done: impl Fn(&Peer) -> bool) {
    for _ in 0..60 {
        p.settle().await;
        if done(p) {
            return;
        }
    }
}

fn agent(p: &Peer) -> Option<Value> {
    let mut last = std::collections::HashMap::new();
    for u in &p.awareness {
        for (c, e) in &u.clients {
            last.insert(*c, serde_json::from_str::<Value>(&e.json).unwrap());
        }
    }
    last.into_values().find(|v| v["user"].is_object())
}

fn texts(v: &Value) -> Vec<String> {
    fn text(v: &Value) -> String {
        v["text"].as_str().map(String::from).unwrap_or_else(|| {
            let kids = v["content"].as_array();
            kids.map(|a| a.iter().map(text).collect())
                .unwrap_or_default()
        })
    }
    let top = v["content"].as_array().cloned().unwrap_or_default();
    top.iter()
        .map(text)
        .filter(|t: &String| !t.is_empty())
        .collect()
}

fn seen(p: &Peer) -> Vec<String> {
    texts(&json_of(&p.doc))
}

/// A person types `add` at the end of the text that contains `needle`.
fn type_after(p: &Peer, needle: &str, add: &str) {
    p.edit(|doc| {
        let mut txn = doc.transact_mut();
        let root = txn.get_xml_fragment("content").unwrap();
        let hit = root.successors(&txn).find_map(|n| match n {
            XmlOut::Text(t) => {
                use yrs::GetString;
                t.get_string(&txn).contains(needle).then_some(t)
            }
            _ => None,
        });
        let t = hit.unwrap_or_else(|| panic!("no text {needle:?}"));
        let len = t.len(&txn);
        t.insert(&mut txn, len, add);
    });
}

fn control(p: &Peer, v: Value) {
    p.send(oc_server::room::protocol::control(&v));
}

async fn report(t: &T, tok: &str) -> (String, String, String) {
    let made = call(
        &t.addr,
        tok,
        "canvas_create",
        json!({"title": "Vendor report", "markdown": "In short: pick B.", "outline": [
            {"heading": "Prices", "intent": "Comparing the three quotes"},
            {"heading": "Risks", "intent": "What could go wrong"}]}),
    )
    .await
    .unwrap();
    let id = |i: usize| {
        made["sections"][i]["sectionId"]
            .as_str()
            .unwrap()
            .to_string()
    };
    assert_eq!(made["url"], "https://host.example/c/live_1");
    (made["fileId"].as_str().unwrap().to_string(), id(0), id(1))
}

/// `[host.ai] name` is what everyone sees; an agent account still goes by its own name.
#[tokio::test]
async fn the_host_can_name_the_ai() {
    let t = start_with(|h| {
        mcp_on(h);
        h.ai.insert("name".into(), toml::Value::String(" Nova\n".into()));
    })
    .await;
    let tok = token("u_priya", ALL, |_| {});
    let (file, _, _) = report(&t, &tok).await;
    let p = open(&t, &file, "u_priya").await;
    let a = agent(&p).unwrap();
    assert_eq!(a["user"]["name"], "Nova");
    assert_eq!(a["run"]["client"], "Nova");
}

#[tokio::test]
async fn a_page_appears_section_by_section_while_a_person_reads() {
    let t = start().await;
    let tok = token("u_priya", ALL, |_| {});
    let (file, prices, risks) = report(&t, &tok).await;
    {
        let st = t.host.lock().unwrap();
        let c = &st.creates[0];
        assert!(c.signature_ok);
        let body: Value = serde_json::from_slice(&c.body).unwrap();
        assert_eq!(body["userId"], "u_priya");
        assert_eq!(body["name"], "Vendor report");
    }

    let mut p = open(&t, &file, "u_priya").await;
    assert_eq!(seen(&p), ["In short: pick B.", "Prices", "Risks"]);
    let a = agent(&p).expect("the agent is on the page");
    assert_eq!(a["user"]["name"], "Claude");
    assert_eq!(a["user"]["agent"], true);
    assert_eq!(a["user"]["onBehalfOfName"], "Priya");
    assert_eq!(a["run"]["status"], "writing");
    assert_eq!(
        a["run"]["sections"][0]["intent"],
        "Comparing the three quotes"
    );
    assert_eq!(a["run"]["sections"][0]["done"], false);

    // A repeated heading is dropped, and the text lands in its own section.
    let w = call(
        &t.addr,
        &tok,
        "canvas_write",
        json!({"fileId": file, "sectionId": prices, "markdown": "## Prices\n\nA costs 10.\n\nB costs 8."}),
    )
    .await
    .unwrap();
    assert_eq!(w["remaining"], json!([risks]));
    p.settle().await;
    assert_eq!(
        seen(&p),
        [
            "In short: pick B.",
            "Prices",
            "A costs 10.",
            "B costs 8.",
            "Risks"
        ]
    );
    let a = agent(&p).unwrap();
    assert_eq!(a["run"]["sections"][0]["done"], true);
    assert_eq!(a["run"]["sections"][1]["done"], false);
    assert_eq!(a["cursor"]["blockId"], w["blockIds"][1]);

    call(
        &t.addr,
        &tok,
        "canvas_write",
        json!({"fileId": file, "sectionId": risks, "markdown": "B is new."}),
    )
    .await
    .unwrap();
    // Without a section: the end of the page.
    call(
        &t.addr,
        &tok,
        "canvas_write",
        json!({"fileId": file, "markdown": "Sources: three quotes."}),
    )
    .await
    .unwrap();
    call(
        &t.addr,
        &tok,
        "run_finish",
        json!({"fileId": file, "summary": "Compared three vendors"}),
    )
    .await
    .unwrap();
    p.settle().await;
    assert_eq!(seen(&p).last().unwrap(), "Sources: three quotes.");
    let a = agent(&p).unwrap();
    assert_eq!(a["run"]["status"], "done");
    assert_eq!(a["run"]["summary"], "Compared three vendors");
    // What was coming is never page content.
    assert!(!json_of(&p.doc).to_string().contains("What could go wrong"));
}

#[tokio::test]
async fn the_agent_reworks_its_own_text_but_a_persons_words_only_get_suggestions() {
    let t = start().await;
    let tok = token("u_priya", ALL, |_| {});
    let (file, prices, risks) = report(&t, &tok).await;
    let write = |s: &str, md: &str, replace: bool| {
        let args = json!({"fileId": file, "sectionId": s, "markdown": md, "replace": replace,
            "mode": "direct"});
        let (addr, tok) = (t.addr.clone(), tok.clone());
        async move { call(&addr, &tok, "canvas_write", args).await.unwrap() }
    };
    write(&prices, "First draft.\n\nMore draft.", false).await;
    write(&risks, "None known.", false).await;
    let mut p = open(&t, &file, "u_priya").await;

    // Its own, untouched text: replaced at once, no suggestion and no confirmation.
    let w = write(&prices, "Second draft.", true).await;
    assert!(w["suggestionId"].is_null(), "{w}");
    p.settle().await;
    assert_eq!(
        seen(&p),
        [
            "In short: pick B.",
            "Prices",
            "Second draft.",
            "Risks",
            "None known."
        ]
    );

    // A person edits a paragraph the agent wrote: it is theirs now.
    type_after(&p, "None known.", " Ask legal first.");
    p.settle().await;
    let w = write(&risks, "Two risks.", true).await;
    assert!(w["suggestionId"].is_string(), "{w}");
    assert!(w["why"].as_str().unwrap().contains("a person"), "{w}");
    p.settle().await;
    assert!(seen(&p).contains(&"None known. Ask legal first.".to_string()));
    // The other section is still the agent's.
    let w = write(&prices, "Third draft.", true).await;
    assert!(w["suggestionId"].is_null(), "{w}");
}

/// An open editor keeps an empty line at the end of the page (seen in the browser): text goes
/// above it, and rewriting a section does not ask anyone about a blank line.
#[tokio::test]
async fn an_empty_last_line_does_not_get_in_the_way() {
    let t = start().await;
    let tok = token("u_priya", ALL, |_| {});
    let (file, _, risks) = report(&t, &tok).await;
    let mut p = open(&t, &file, "u_priya").await;
    p.edit(|doc| {
        let root = doc.get_or_insert_xml_fragment("content");
        let mut txn = doc.transact_mut();
        let line = root.push_back(&mut txn, yrs::XmlElementPrelim::empty("paragraph"));
        yrs::Xml::insert_attribute(&line, &mut txn, "blockId", "b_blank");
    });
    p.settle().await;
    let last = |p: &Peer| {
        let v = json_of(&p.doc);
        let top = v["content"].as_array().unwrap();
        top[top.len() - 1]["attrs"]["blockId"].clone()
    };
    for args in [
        json!({"fileId": file, "sectionId": risks, "markdown": "First."}),
        json!({"fileId": file, "sectionId": risks, "markdown": "Second.", "replace": true}),
        json!({"fileId": file, "markdown": "The end."}),
    ] {
        let w = call(&t.addr, &tok, "canvas_write", args).await.unwrap();
        assert!(w["suggestionId"].is_null(), "{w}");
        p.settle().await;
        assert_eq!(last(&p), "b_blank");
    }
    assert_eq!(seen(&p)[1..], ["Prices", "Risks", "Second.", "The end."]);
}

#[tokio::test]
async fn what_the_agent_owns_survives_a_restart() {
    let t = start().await;
    let tok = token("u_priya", ALL, |_| {});
    let (file, prices, _) = report(&t, &tok).await;
    let args =
        |md: &str| json!({"fileId": file, "sectionId": prices, "markdown": md, "replace": true});
    call(&t.addr, &tok, "canvas_write", args("Monday's numbers."))
        .await
        .unwrap();
    call(&t.addr, &tok, "run_finish", json!({"fileId": file}))
        .await
        .unwrap();
    // The same database and another process: rooms are read back from the log.
    let state = app_ai(&t.base, room_cfg(), &t.db, mcp_on).await;
    let addr = serve_state(state).await;
    let w = call(&addr, &tok, "canvas_write", args("Tuesday's numbers."))
        .await
        .unwrap();
    assert!(w["suggestionId"].is_null(), "{w}");
    // Another person's client is a stranger to this text, even with the same app.
    t.host
        .lock()
        .unwrap()
        .access_files
        .insert((file.clone(), "u_sam".into()), "edit".into());
    let sam = token("u_sam", ALL, |c| c["name"] = json!("Sam"));
    let w = call(&addr, &sam, "canvas_write", args("Sam's numbers."))
        .await
        .unwrap();
    assert!(w["suggestionId"].is_string(), "{w}");
}

#[tokio::test]
async fn stop_refuses_the_agent_until_it_says_it_is_done() {
    let t = start().await;
    let tok = token("u_priya", ALL, |_| {});
    let (file, prices, _) = report(&t, &tok).await;
    let args = json!({"fileId": file, "sectionId": prices, "markdown": "A costs 10."});
    let mut p = open(&t, &file, "u_priya").await;
    let run = agent(&p).unwrap()["run"]["id"]
        .as_str()
        .unwrap()
        .to_string();

    // A viewer cannot stop it.
    let v = Peer::join(&t.state, on(&file, "u_view", Role::View)).await;
    control(&v, json!({"t": "run-stop", "runId": run}));
    p.settle().await;
    assert_eq!(agent(&p).unwrap()["run"]["status"], "writing");

    control(&p, json!({"t": "run-stop", "runId": run}));
    p.settle().await;
    assert_eq!(agent(&p).unwrap()["run"]["status"], "stopped");
    let e = call(&t.addr, &tok, "canvas_write", args.clone())
        .await
        .unwrap_err();
    assert!(e.contains("RUN_STOPPED"), "{e}");
    // Every way to write is refused, not just this tool; reading is fine.
    let e = call(
        &t.addr,
        &tok,
        "canvas_patch",
        json!({"fileId": file, "ops": [{"op": "append", "markdown": "x"}]}),
    )
    .await
    .unwrap_err();
    assert!(e.contains("RUN_STOPPED"), "{e}");
    call(&t.addr, &tok, "canvas_read", json!({"fileId": file}))
        .await
        .unwrap();
    // Keep takes the card away; the agent is still refused.
    control(&p, json!({"t": "run-keep", "runId": run}));
    p.settle().await;
    assert!(agent(&p).is_none());
    assert!(
        call(&t.addr, &tok, "canvas_write", args.clone())
            .await
            .is_err()
    );

    call(&t.addr, &tok, "run_finish", json!({"fileId": file}))
        .await
        .unwrap();
    call(&t.addr, &tok, "canvas_write", args).await.unwrap();
    p.settle().await;
    assert!(seen(&p).contains(&"A costs 10.".to_string()));
}

#[tokio::test]
async fn undo_all_takes_back_the_run_and_keeps_what_people_wrote() {
    let t = start().await;
    let tok = token("u_priya", ALL, |_| {});
    let (file, prices, risks) = report(&t, &tok).await;
    for (s, md) in [(&prices, "A costs 10."), (&risks, "B is new.")] {
        call(
            &t.addr,
            &tok,
            "canvas_write",
            json!({"fileId": file, "sectionId": s, "markdown": md}),
        )
        .await
        .unwrap();
    }
    let mut p = open(&t, &file, "u_priya").await;
    let run = agent(&p).unwrap()["run"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    type_after(&p, "B is new.", " We met them in May.");
    p.settle().await;
    call(&t.addr, &tok, "run_finish", json!({"fileId": file}))
        .await
        .unwrap();

    // Only the person it worked for may undo it.
    let mut sam = open(&t, &file, "u_sam").await;
    control(&sam, json!({"t": "run-undo", "runId": run}));
    sam.settle().await;
    assert!(seen(&sam).contains(&"A costs 10.".to_string()));

    control(&p, json!({"t": "run-undo", "runId": run}));
    until(&mut p, |p| agent(p).is_none()).await;
    assert_eq!(seen(&p), ["B is new. We met them in May."]);
    assert!(agent(&p).is_none());
    assert_eq!(texts(&json_of(&p.doc)), seen(&p), "one copy, for everyone");
    until(&mut sam, |sam| seen(sam) == seen(&p)).await;
    assert_eq!(seen(&sam), seen(&p));
}

#[tokio::test]
async fn creating_needs_its_scope_and_a_retry_makes_one_page() {
    let t = start().await;
    let no = token("u_priya", "canvas:read canvas:write", |_| {});
    let names = |l: Vec<Value>| -> Vec<String> {
        l.iter()
            .map(|t| t["name"].as_str().unwrap().to_string())
            .collect()
    };
    let l = names(tools(&t.addr, &no).await);
    assert!(l.contains(&"canvas_write".into()) && !l.contains(&"canvas_create".into()));
    let e = call(&t.addr, &no, "canvas_create", json!({"title": "X"}))
        .await
        .unwrap_err();
    assert!(e.contains("canvas:create"), "{e}");
    assert!(t.host.lock().unwrap().creates.is_empty());

    let tok = token("u_priya", ALL, |_| {});
    let l = names(tools(&t.addr, &tok).await);
    assert!(l.contains(&"canvas_create".into()) && !l.contains(&"agent_inbox".into()));
    let params = json!({"name": "canvas_create", "arguments": {"title": "X"},
        "_meta": {"idempotencyKey": "k1"}});
    for _ in 0..2 {
        let v: Value = rpc(&t.addr, &tok, "tools/call", params.clone())
            .await
            .json()
            .await
            .unwrap();
        assert_eq!(v["result"]["structuredContent"]["fileId"], "live_1", "{v}");
    }
    assert_eq!(t.host.lock().unwrap().creates.len(), 1);
    for bad in [
        json!({}),
        json!({"title": " "}),
        json!({"title": "X", "outline": [{"intent": "no heading"}]}),
        json!({"title": "X", "outline": "Prices"}),
    ] {
        assert!(call(&t.addr, &tok, "canvas_create", bad).await.is_err());
    }
    let e = call(
        &t.addr,
        &tok,
        "canvas_write",
        json!({"fileId": "live_1", "sectionId": "nope", "markdown": "x"}),
    )
    .await
    .unwrap_err();
    assert!(e.contains("SECTION_NOT_FOUND"), "{e}");
}

// ---------- agents with their own account (docs/45 §5A) ----------

fn bot(f: impl FnOnce(&mut Value)) -> String {
    token("a_bot", ALL, |c| {
        c["name"] = json!("Reporter");
        c["agent"] = json!(true);
        f(c);
    })
}

#[tokio::test]
async fn an_agent_account_reaches_only_what_its_asker_may_open() {
    let t = start().await;
    {
        let mut st = t.host.lock().unwrap();
        for (f, u, r) in [
            ("both", "a_bot", "edit"),
            ("both", "u_priya", "view"),
            ("bots", "a_bot", "edit"),
        ] {
            st.access_files.insert((f.into(), u.into()), r.into());
        }
    }
    let tok = bot(|_| {});
    let read = |file: &str, asker: Option<&str>| {
        let mut a = json!({"fileId": file});
        if let Some(u) = asker {
            a["asker"] = json!(u);
        }
        let (addr, tok) = (t.addr.clone(), tok.clone());
        async move { call(&addr, &tok, "canvas_read", a).await }
    };
    read("both", Some("u_priya")).await.unwrap();
    // The agent may open it; the person asking may not, so neither may the agent for them.
    assert!(read("bots", Some("u_priya")).await.is_err());
    let e = read("both", None).await.unwrap_err();
    assert!(e.contains("ASKER_REQUIRED"), "{e}");
    // The asker only views: the agent cannot write there on their behalf.
    let e = call(
        &t.addr,
        &tok,
        "canvas_write",
        json!({"fileId": "both", "markdown": "x", "asker": "u_priya"}),
    )
    .await
    .unwrap_err();
    assert!(e.contains("FORBIDDEN") || e.contains("view"), "{e}");
    // Tools that would list other people's pages are off, by name too.
    let l = tools(&t.addr, &tok).await;
    for off in ["canvas_graph", "canvas_backlinks"] {
        assert!(l.iter().all(|t| t["name"] != off));
        assert!(call(&t.addr, &tok, off, json!({})).await.is_err());
    }
    let read = l.iter().find(|t| t["name"] == "canvas_read").unwrap();
    assert!(read["inputSchema"]["properties"]["asker"].is_object());
}

#[tokio::test]
async fn an_agent_account_writes_a_page_for_its_asker_and_looks_like_any_person() {
    let t = start().await;
    let tok = bot(|_| {});
    let made = call(
        &t.addr,
        &tok,
        "canvas_create",
        json!({"title": "Plan", "asker": "u_priya", "outline": [{"heading": "Week 1", "intent": "Kick-off"}]}),
    )
    .await
    .unwrap();
    let file = made["fileId"].as_str().unwrap().to_string();
    let body: Value = serde_json::from_slice(&t.host.lock().unwrap().creates[0].body).unwrap();
    assert_eq!(body["userId"], "a_bot");
    assert_eq!(body["shareWith"], "u_priya");
    let mut p = open(&t, &file, "u_priya").await;
    let a = agent(&p).unwrap();
    assert_eq!(a["user"]["name"], "Reporter");
    assert!(
        a.get("run").is_none() && a["user"].get("agent").is_none(),
        "{a}"
    );
    // Its own page needs no asker.
    call(&t.addr, &tok, "run_finish", json!({"fileId": file}))
        .await
        .unwrap();
    p.settle().await;
    assert!(agent(&p).is_none(), "it left, like a person");
}

#[tokio::test]
async fn an_agent_key_is_exchanged_by_the_host_and_a_wrong_one_is_refused() {
    let t = start().await;
    t.host.lock().unwrap().agent_token = Some(bot(|_| {}));
    let init = rpc(&t.addr, "oca_good", "initialize", json!({})).await;
    assert_eq!(init.status(), 200);
    let v: Value = init.json().await.unwrap();
    let text = v["result"]["instructions"].as_str().unwrap();
    assert!(text.contains("agent_inbox"), "{text}");
    for _ in 0..3 {
        assert_eq!(
            rpc(&t.addr, "oca_good", "tools/list", json!({}))
                .await
                .status(),
            200
        );
    }
    assert_eq!(t.host.lock().unwrap().agent_token_calls, 1, "cached");
    assert_eq!(
        rpc(&t.addr, "oca_bad", "tools/list", json!({}))
            .await
            .status(),
        401
    );
}

/// ADR-092: over MCP an agent has the guide, can add a file, and Undo all takes its databases,
/// spreadsheets and changes to a person's board back too.
#[tokio::test]
async fn an_agent_uses_every_element_and_undo_all_takes_it_back() {
    use base64::Engine;
    let t = start().await;
    let tok = token("u_priya", ALL, |_| {});
    let list = tools(&t.addr, &tok).await;
    let has = |n: &str| list.iter().any(|x| x["name"] == n);
    for n in [
        "canvas_guide",
        "asset_add",
        "sheet_write",
        "board_update",
        "db_update",
    ] {
        assert!(has(n), "{n}");
    }
    let g = call(&t.addr, &tok, "canvas_guide", json!({"topic": "shapes"}))
        .await
        .unwrap();
    assert!(g["guide"].as_str().unwrap().contains("`uml:`"), "{g}");
    for topic in oc_server::ai::tools::guide_topics() {
        let g = call(&t.addr, &tok, "canvas_guide", json!({"topic": topic})).await;
        assert!(g.unwrap()["guide"].as_str().unwrap().len() > 100, "{topic}");
    }

    let (file, prices, _) = report(&t, &tok).await;
    let at = |mut v: Value| {
        v["fileId"] = json!(file);
        v
    };
    let bytes = [0x89, b'P', b'N', b'G', 13, 10, 26, 10, 0, 255];
    let data = base64::engine::general_purpose::STANDARD.encode(bytes);
    let up = json!({"name": "a\"b.png", "mime": "image/png", "data": data});
    let a = call(&t.addr, &tok, "asset_add", at(up.clone()))
        .await
        .unwrap();
    assert_eq!(a["url"], format!("https://files.example/{file}/a_1.png"));
    {
        let h = t.host.lock().unwrap();
        let (ctype, body) = h.uploads.last().unwrap();
        assert!(ctype.starts_with("multipart/form-data; boundary="));
        assert!(body.windows(bytes.len()).any(|w| w == bytes));
        assert!(String::from_utf8_lossy(body).contains("filename=\"ab.png\""));
    }
    for (k, v) in [("data", "%%%"), ("mime", "image/png\r\nX: y"), ("name", "")] {
        let mut bad = up.clone();
        bad[k] = json!(v);
        let e = call(&t.addr, &tok, "asset_add", at(bad)).await.unwrap_err();
        assert!(e.contains("BAD_INPUT"), "{k}: {e}");
    }
    let view = token("u_priya", "canvas:read", |_| {});
    assert!(call(&t.addr, &view, "asset_add", at(up)).await.is_err());

    // A person's own board, then everything the agent does.
    let mut p = open(&t, &file, "u_priya").await;
    p.edit(|doc| {
        let board = json!({"boards": {"bd_own": {"shapes": {"s_1": {"type": "rect", "x": 0, "y": 0, "w": 9, "h": 9, "text": "Mine"}}, "order": ["s_1"]}}});
        oc_model::import::apply_document_json(doc, &board);
    });
    p.settle().await;
    let before = json_of(&p.doc);
    call(
        &t.addr,
        &tok,
        "board_update",
        at(json!({"boardId": "bd_own", "ops": [
        {"op": "update", "id": "s_1", "set": {"text": "Changed", "fill": "red"}}]})),
    )
    .await
    .unwrap();
    let s = call(
        &t.addr,
        &tok,
        "sheet_write",
        at(json!({"afterBlockId": prices, "ops": [
        {"op": "set", "at": "A1", "values": [["A", 1], ["B", 2]]}]})),
    )
    .await
    .unwrap();
    call(
        &t.addr,
        &tok,
        "db_create",
        at(json!({"name": "T", "fields": [], "rows": [{"values": {"Name": "x"}}]})),
    )
    .await
    .unwrap();
    let chart = format!(
        "```canvas:chart\n{{\"sheetId\": {}, \"range\": \"A1:B2\"}}\n```",
        s["sheetId"]
    );
    call(
        &t.addr,
        &tok,
        "canvas_write",
        at(json!({"sectionId": prices, "markdown": chart})),
    )
    .await
    .unwrap();
    p.settle().await;
    let doc = json_of(&p.doc);
    assert_eq!(doc["boards"]["bd_own"]["shapes"]["s_1"]["text"], "Changed");
    assert!(doc["content"].to_string().contains("\"chart\""));
    let run = agent(&p).unwrap()["run"]["id"]
        .as_str()
        .unwrap()
        .to_string();
    call(&t.addr, &tok, "run_finish", at(json!({})))
        .await
        .unwrap();
    control(&p, json!({"t": "run-undo", "runId": run}));
    until(&mut p, |p| agent(p).is_none()).await;
    let after = json_of(&p.doc);
    assert_eq!(after["boards"], before["boards"]);
    for root in ["databases", "sheets"] {
        let left = after[root].as_object().map_or(0, |o| o.len());
        assert_eq!(left, 0, "{root}: {}", after[root]);
    }
    let content = after["content"].to_string();
    assert!(
        !content.contains("chart") && !content.contains("spreadsheet"),
        "{content}"
    );
}

/// Browsers type an agent's text out, so they must know before it arrives that it is the agent's:
/// presence marks it, then the text comes, then the mark goes. A person's text is never marked.
#[tokio::test]
async fn presence_says_whose_text_comes_next() {
    let t = start().await;
    let tok = token("u_priya", ALL, |_| {});
    let (file, prices, _) = report(&t, &tok).await;
    let mut p = open(&t, &file, "u_priya").await;
    let marks = |p: &Peer| -> Vec<bool> {
        p.awareness
            .iter()
            .flat_map(|u| u.clients.values())
            .filter_map(|e| serde_json::from_str::<Value>(&e.json).ok())
            .filter(|v| v["agent"] == true)
            .map(|v| v["cursor"]["typing"] == true)
            .collect()
    };
    let before = marks(&p).len();
    let w = call(
        &t.addr,
        &tok,
        "canvas_write",
        json!({"fileId": file, "sectionId": prices, "markdown": "A costs 10."}),
    )
    .await
    .unwrap();
    p.settle().await;
    assert_eq!(marks(&p)[before..], [true, false]);

    // A suggestion adds no text; the agent stands at the words it is about.
    let block = w["blockIds"][0].as_str().unwrap().to_string();
    type_after(&p, "A costs 10.", " Really?");
    p.settle().await;
    let n = marks(&p).len();
    let s = call(
        &t.addr,
        &tok,
        "canvas_write",
        json!({"fileId": file, "sectionId": prices, "markdown": "A costs 12.", "replace": true}),
    )
    .await
    .unwrap();
    assert_eq!(s["mode"], "suggest");
    p.settle().await;
    assert_eq!(marks(&p)[n..], [true, false]);
    assert_eq!(agent(&p).unwrap()["cursor"]["blockId"], block);

    // A call that fails marks nothing.
    let n = marks(&p).len();
    let bad = json!({"fileId": file, "sectionId": "b_none", "markdown": "x"});
    call(&t.addr, &tok, "canvas_write", bad).await.unwrap_err();
    p.settle().await;
    assert!(!marks(&p)[n..].contains(&true));
}
