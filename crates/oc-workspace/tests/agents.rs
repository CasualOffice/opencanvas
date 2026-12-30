// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

//! Agents as users (docs/45 §5A), with the Workspace and the real engine in one process: an
//! admin creates an agent, the agent makes a page for the person who asked, over MCP with its
//! key, and that person finds it in the Workspace like a page from any colleague.

use std::net::SocketAddr;

use oc_workspace::config::WsConfig;
use oc_workspace::secrets::Secrets;
use serde_json::{Value, json};

struct T {
    base: String,
    ws: oc_workspace::Ws,
    http: reqwest::Client,
}

async fn start() -> T {
    start_with(|_| {}).await
}

/// Starts read the environment, so they run one at a time.
static STARTING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

async fn start_with(tweak: impl FnOnce(&mut WsConfig)) -> T {
    let _one = STARTING.lock().await;
    let dir = std::env::temp_dir().join(format!("ws-agents-{}", oc_workspace::util::token(8)));
    std::fs::create_dir_all(&dir).unwrap();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let mut cfg = WsConfig::for_tests(&dir);
    cfg.bind = addr.to_string();
    cfg.engine_url = format!("http://{addr}");
    cfg.callback_base = format!("http://{addr}/api/ws/oc");
    tweak(&mut cfg);
    let secrets = Secrets::for_tests();
    // SAFETY: starts hold a lock; set before the engine reads its configuration.
    unsafe {
        std::env::set_var("OC_KEK", &secrets.kek_b64);
        std::env::set_var(
            "DATABASE_URL",
            format!("sqlite://{}/engine.db?mode=rwc", dir.display()),
        );
    }
    let mut ecfg = oc_server::config::Config::from_env().unwrap();
    ecfg.bind = addr.to_string();
    ecfg.ai = Some(oc_server::ai::config::AiConfig {
        enabled: true,
        ..Default::default()
    });
    let toml = oc_workspace::engine::host_toml(&cfg, &secrets, "");
    let hosts = oc_server::hosts::Hosts::parse(&toml, None).unwrap();
    let engine = oc_server::build(ecfg, hosts).await.unwrap();
    let ws = oc_workspace::WsState::new(cfg, secrets).await.unwrap();
    oc_workspace::agents::watch(ws.clone());
    let app = oc_workspace::router(ws.clone()).fallback_service(oc_server::app(engine));
    tokio::spawn(async move {
        axum::serve(
            listener,
            app.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .await
        .unwrap();
    });
    T {
        base: format!("http://{addr}"),
        ws,
        http: reqwest::Client::new(),
    }
}

impl T {
    fn port(&self) -> &str {
        self.base.rsplit(':').next().unwrap()
    }

    async fn api(&self, method: &str, path: &str, cookie: &str, body: Value) -> (u16, Value) {
        let r = self
            .http
            .request(
                method.parse().unwrap(),
                format!("{}/api/ws{path}", self.base),
            )
            .header("x-requested-with", "opencanvas-workspace")
            .header("cookie", cookie)
            .json(&body)
            .send()
            .await
            .unwrap();
        let s = r.status().as_u16();
        (s, r.json().await.unwrap_or(Value::Null))
    }

    async fn sign_in(&self, path: &str, body: Value) -> String {
        let r = self
            .http
            .post(format!("{}/api/ws{path}", self.base))
            .header("x-requested-with", "opencanvas-workspace")
            .json(&body)
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        let c = r.headers()["set-cookie"].to_str().unwrap();
        c.split(';').next().unwrap().to_string()
    }

    async fn member(&self, owner: &str, name: &str, email: &str) -> (String, String) {
        let inv = json!({"kind": "org", "role": "member", "email": email});
        let (_, inv) = self.api("POST", "/invites", owner, inv).await;
        let c = self
            .sign_in(
                "/auth/signup",
                json!({"invite": inv["token"], "name": name, "password": "quiet harbor seven"}),
            )
            .await;
        let (_, me) = self.api("GET", "/me", &c, json!({})).await;
        let id = me["id"].as_str().or(me["user"]["id"].as_str()).unwrap();
        (c, id.to_string())
    }

    async fn rpc(&self, key: &str, method: &str, params: Value) -> (u16, Value) {
        let r = self
            .http
            .post(format!("{}/mcp/{}", self.base, self.ws.cfg.host_id))
            .bearer_auth(key)
            .json(&json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}))
            .send()
            .await
            .unwrap();
        let s = r.status().as_u16();
        (s, r.json().await.unwrap_or(Value::Null))
    }

    async fn tool(&self, key: &str, name: &str, args: Value) -> Result<Value, String> {
        let (s, v) = self
            .rpc(key, "tools/call", json!({"name": name, "arguments": args}))
            .await;
        assert_eq!(s, 200, "{v}");
        let r = &v["result"];
        if r["isError"] == true {
            return Err(r["content"][0]["text"].as_str().unwrap().into());
        }
        let c = &r["structuredContent"];
        Ok(if c["data"].is_object() {
            c["data"].clone()
        } else {
            c.clone()
        })
    }

    async fn cli(&self, args: &[&str]) -> String {
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        oc_workspace::agents::cli(&self.ws, &args).await.unwrap()
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_agent_works_for_people_like_a_colleague() {
    let t = start().await;
    let priya = t
        .sign_in(
            "/setup",
            json!({"orgName": "Acme", "adminName": "Priya Nair", "adminEmail": "priya@acme.example", "adminPassword": "plum orbit lantern", "workspaceName": "Product", "sample": false}),
        )
        .await;
    let (asha, asha_id) = t.member(&priya, "Asha Rao", "asha@acme.example").await;
    let (ravi, ravi_id) = t.member(&priya, "Ravi Shah", "ravi@acme.example").await;

    // Only admins make agents.
    let new = json!({"name": "Report Agent", "description": "Writes reports"});
    assert_eq!(
        t.api("POST", "/admin/agents", &asha, new.clone()).await.0,
        403
    );
    let (s, made) = t.api("POST", "/admin/agents", &priya, new).await;
    assert_eq!(s, 201, "{made}");
    let (bot, key) = (made["id"].as_str().unwrap(), made["key"].as_str().unwrap());
    let stored: String = sqlx::query_scalar("SELECT key_hash FROM agent_keys")
        .fetch_one(&t.ws.db.pool)
        .await
        .unwrap();
    assert!(!stored.contains(&key[4..]));

    // It connects with the key; a wrong key does not.
    let (s, init) = t.rpc(key, "initialize", json!({})).await;
    assert_eq!(s, 200, "{init}");
    assert_eq!(t.rpc("oca_wrong", "initialize", json!({})).await.0, 401);

    // Asha asks in the agent's own chat: it makes the page for her and gives her the link.
    let found = t
        .tool(key, "people_find", json!({"q": "asha"}))
        .await
        .unwrap();
    assert_eq!(
        found,
        json!({"people": [{"id": asha_id, "name": "Asha Rao"}]})
    );
    let page = t
        .tool(
            key,
            "canvas_create",
            json!({"title": "Q4 support report", "asker": asha_id,
                "outline": [{"heading": "Summary", "intent": "The main numbers"}]}),
        )
        .await
        .unwrap();
    let file = page["fileId"].as_str().unwrap();
    assert!(
        page["url"]
            .as_str()
            .unwrap()
            .ends_with(&format!("/ws/c/{file}"))
    );
    let section = &page["sections"][0]["sectionId"];
    t.tool(
        key,
        "canvas_write",
        json!({"fileId": file, "sectionId": section, "markdown": "Tickets fell by 12%."}),
    )
    .await
    .unwrap();
    t.tool(key, "run_finish", json!({"fileId": file}))
        .await
        .unwrap();

    // Asha is told by name, opens it with full access, and Ravi cannot.
    let (_, n) = t.api("GET", "/notifications", &asha, json!({})).await;
    assert_eq!(n["items"][0]["kind"], "share", "{n}");
    assert_eq!(n["items"][0]["byName"], "Report Agent");
    assert_eq!(n["items"][0]["canvasName"], "Q4 support report");
    let open = format!("/canvases/{file}/launch");
    let (s, l) = t.api("POST", &open, &asha, json!({})).await;
    assert_eq!((s, &l["role"]), (200, &json!("full")), "{l}");
    assert_ne!(t.api("POST", &open, &ravi, json!({})).await.0, 200);

    // Working for Ravi, the agent cannot read Asha's page either, nor find it.
    let read = |asker: &str| {
        let a = json!({"fileId": file, "asker": asker});
        async { t.tool(key, "canvas_read", a).await }
    };
    assert!(read(&asha_id).await.unwrap().to_string().contains("12%"));
    assert!(read(&ravi_id).await.is_err());
    // It has no access to what nobody shared with it, whoever it names.
    let wid: String = sqlx::query_scalar("SELECT id FROM workspaces WHERE personal_owner = ?")
        .bind(&asha_id)
        .fetch_one(&t.ws.db.pool)
        .await
        .unwrap();
    let mine = json!({"workspaceId": wid, "name": "Hiring plan"});
    let (s, private) = t.api("POST", "/canvases", &asha, mine).await;
    assert_eq!(s, 201, "{private}");
    let private = private["id"].as_str().unwrap();
    let a = json!({"fileId": private, "asker": asha_id});
    assert!(t.tool(key, "canvas_read", a).await.is_err());

    // It shares its page with Ravi, without lowering Asha's access.
    let to =
        json!({"fileId": file, "people": [ravi_id, asha_id], "role": "view", "asker": asha_id});
    let r = t.tool(key, "canvas_share", to).await.unwrap();
    assert_eq!(r["shared"], json!([ravi_id]));
    assert_eq!(
        t.api("POST", &open, &ravi, json!({})).await.1["role"],
        "view"
    );
    assert_eq!(
        t.api("POST", &open, &asha, json!({})).await.1["role"],
        "full"
    );
    let e = t
        .tool(
            key,
            "canvas_share",
            json!({"fileId": file, "people": ["u_x"], "role": "view", "asker": asha_id}),
        )
        .await
        .unwrap_err();
    assert!(e.contains("no such person"), "{e}");

    // Sharing a page with the agent is a request in its inbox, with the person who asked.
    let share = json!({"principalKind": "user", "principalId": bot, "role": "edit"});
    let path = format!("/canvases/{private}/shares");
    let (s, v) = t.api("PUT", &path, &asha, share).await;
    assert_eq!(s, 200, "{v}");
    let inbox = t.tool(key, "agent_inbox", json!({})).await.unwrap();
    assert_eq!(inbox["items"].as_array().unwrap().len(), 1, "{inbox}");
    assert_eq!(inbox["items"][0]["fileId"], *private);
    assert_eq!(inbox["items"][0]["asker"], asha_id);
    let since = json!({"since": inbox["cursor"]});
    let again = t.tool(key, "agent_inbox", since).await.unwrap();
    assert_eq!(again["items"], json!([]));

    // Never an admin.
    let up = json!({"role": "admin"});
    let user = format!("/admin/users/{bot}");
    assert_eq!(t.api("PATCH", &user, &priya, up).await.0, 400);

    // Paused: out at once, even with a token it already has.
    let one = format!("/admin/agents/{bot}");
    assert_eq!(
        t.api("PATCH", &one, &priya, json!({"paused": true}))
            .await
            .0,
        200
    );
    assert!(read(&asha_id).await.is_err());
    assert!(
        t.tool(key, "canvas_create", json!({"title": "X"}))
            .await
            .is_err()
    );
    assert!(t.tool(key, "agent_inbox", json!({})).await.is_err());
    assert_eq!(
        t.api("PATCH", &one, &priya, json!({"paused": false}))
            .await
            .0,
        200
    );
    assert!(read(&asha_id).await.is_ok());

    // Removed: its page belongs to the responsible person, and Asha keeps hers.
    assert_eq!(t.api("DELETE", &one, &priya, json!({})).await.0, 204);
    assert!(read(&asha_id).await.is_err());
    assert_eq!(
        t.api("POST", &open, &priya, json!({})).await.1["role"],
        "full"
    );
    assert_eq!(
        t.api("POST", &open, &asha, json!({})).await.1["role"],
        "full"
    );
    assert_eq!(
        t.api("POST", &format!("{one}/keys"), &priya, json!({}))
            .await
            .0,
        404
    );

    // The same from the command line.
    let out = t
        .cli(&[
            "create",
            "--name",
            "Night Agent",
            "--responsible",
            "priya@acme.example",
        ])
        .await;
    let key = out.split_whitespace().last().unwrap();
    assert_eq!(t.rpc(key, "tools/list", json!({})).await.0, 200);
    let l = t.cli(&["list"]).await;
    assert!(
        l.contains("Night Agent") && !l.contains("Report Agent"),
        "{l}"
    );
    let id = l.split_whitespace().next().unwrap().to_string();
    t.cli(&["pause", &id]).await;
    assert!(t.cli(&["list"]).await.contains("paused"));
    t.cli(&["remove", &id]).await;
    assert_eq!(t.cli(&["list"]).await, "No agents.");
}

async fn owner(t: &T) -> String {
    t.sign_in(
        "/setup",
        json!({"orgName": "Acme", "adminName": "Priya Nair", "adminEmail": "priya@acme.example", "adminPassword": "plum orbit lantern", "workspaceName": "Product", "sample": false}),
    )
    .await
}

/// ADR-093: a token in the AI app's configuration is all it takes; no sign-in screen.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn a_person_connects_their_own_ai_with_a_token() {
    let t = start().await;
    let priya = owner(&t).await;
    let (asha, asha_id) = t.member(&priya, "Asha Rao", "asha@acme.example").await;
    let mk = |c: String, b: Value| {
        let t = &t;
        async move { t.api("POST", "/me/ai-tokens", &c, b).await }
    };
    let (s, made) = mk(asha.clone(), json!({"name": "Laptop AI"})).await;
    assert_eq!(s, 201, "{made}");
    let tok = made["token"].as_str().unwrap();
    // What it answers is the configuration, ready to paste, and it works as it stands.
    let conf = &made["config"]["mcpServers"]["opencanvas"];
    assert_eq!(conf["headers"]["Authorization"], format!("Bearer {tok}"));
    // A server without a public address gives this machine's, in full.
    assert_eq!(
        conf["url"],
        format!("http://localhost:{}/mcp/workspace", t.port())
    );
    let stored: String = sqlx::query_scalar("SELECT token_hash FROM ai_tokens")
        .fetch_one(&t.ws.db.pool)
        .await
        .unwrap();
    assert!(!stored.contains(&tok[4..]));
    assert_eq!(t.rpc("ocp_wrong", "initialize", json!({})).await.0, 401);

    // It writes as Asha, on her own page, and never as an agent account.
    let page = t
        .tool(tok, "canvas_create", json!({"title": "Plan"}))
        .await
        .unwrap();
    let file = page["fileId"].as_str().unwrap();
    t.tool(
        tok,
        "canvas_write",
        json!({"fileId": file, "markdown": "Ship it."}),
    )
    .await
    .unwrap();
    assert_eq!(
        page["url"],
        format!("http://localhost:{}/ws/c/{file}", t.port())
    );
    let open = format!("/canvases/{file}/launch");
    assert_eq!(t.api("POST", &open, &asha, json!({})).await.0, 200);
    assert_ne!(t.api("POST", &open, &priya, json!({})).await.0, 200);
    let (_, l) = t.rpc(tok, "tools/list", json!({})).await;
    let l = l.to_string();
    assert!(l.contains("sheet_write") && !l.contains("agent_inbox"));

    // No more access than its person has: Priya's page is out of reach.
    let (_, p2) = mk(
        priya.clone(),
        json!({"name": "AI", "readOnly": true, "days": 1}),
    )
    .await;
    let read = p2["token"].as_str().unwrap();
    assert!(
        t.tool(read, "canvas_read", json!({"fileId": file}))
            .await
            .is_err()
    );
    // Read only means read only.
    let (_, l) = t.rpc(read, "tools/list", json!({})).await;
    let l = l.to_string();
    assert!(
        l.contains("canvas_read") && !l.contains("canvas_write") && !l.contains("canvas_create")
    );

    // The list never shows a token, and shows each person only their own.
    let (_, l) = t.api("GET", "/me/ai-tokens", &asha, json!({})).await;
    assert_eq!(l["tokens"].as_array().unwrap().len(), 1, "{l}");
    assert_eq!(l["tokens"][0]["name"], "Laptop AI");
    assert!(l["tokens"][0]["lastUsedAt"].is_i64() && !l.to_string().contains("ocp_"));
    for b in [
        json!({"name": " "}),
        json!({"name": "x", "days": 0}),
        json!({"name": "x", "days": 366}),
    ] {
        assert_eq!(mk(asha.clone(), b).await.0, 400);
    }
    assert_eq!(t.api("GET", "/me/ai-tokens", "", json!({})).await.0, 401);
    // A token is for MCP: it is no way into the web app's API.
    let r = t
        .http
        .get(format!("{}/api/ws/me", t.base))
        .bearer_auth(tok)
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 401);

    // Gone: removed (by its owner only), expired, a new password, suspended.
    let gone = |tok: &str| {
        let q = json!({"key": tok});
        let t = &t;
        async move {
            oc_workspace::ai_tokens::find(&t.ws, q["key"].as_str().unwrap())
                .await
                .unwrap()
                .is_none()
        }
    };
    let path = format!("/me/ai-tokens/{}", made["id"].as_str().unwrap());
    assert_eq!(t.api("DELETE", &path, &priya, json!({})).await.0, 404);
    assert!(!gone(tok).await);
    assert_eq!(t.api("DELETE", &path, &asha, json!({})).await.0, 204);
    assert!(gone(tok).await);
    let next = |c: String| {
        let r = mk(c, json!({"name": "Again"}));
        async { r.await.1["token"].as_str().unwrap().to_string() }
    };
    let k = next(asha.clone()).await;
    sqlx::query("UPDATE ai_tokens SET expires_at = 1")
        .execute(&t.ws.db.pool)
        .await
        .unwrap();
    assert!(gone(&k).await);
    assert_eq!(t.rpc(&k, "initialize", json!({})).await.0, 401);
    let k = next(asha.clone()).await;
    let pw = json!({"current": "quiet harbor seven", "password": "amber window eleven"});
    let (s, v) = t.api("POST", "/me/password", &asha, pw).await;
    assert_eq!(s, 200, "{v}");
    assert!(gone(&k).await);
    let k = next(asha.clone()).await;
    assert_eq!(t.rpc(&k, "initialize", json!({})).await.0, 200);
    let (s, v) = t
        .api(
            "PATCH",
            &format!("/admin/users/{asha_id}"),
            &priya,
            json!({"status": "suspended"}),
        )
        .await;
    assert_eq!(s, 200, "{v}");
    assert!(gone(&k).await);
    // Coming back does not bring the token back.
    let back = json!({"status": "active"});
    t.api("PATCH", &format!("/admin/users/{asha_id}"), &priya, back)
        .await;
    assert!(gone(&k).await);
    t.api(
        "PATCH",
        &format!("/admin/users/{asha_id}"),
        &priya,
        json!({"status": "suspended"}),
    )
    .await;
    // Even while the engine still remembers the token, nothing opens.
    assert!(
        t.tool(&k, "canvas_read", json!({"fileId": file}))
            .await
            .is_err()
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn tokens_from_the_command_line_and_the_operators_switch() {
    let t = start().await;
    owner(&t).await;
    let cli = |a: &str| {
        let a: Vec<String> = a.split(' ').map(String::from).collect();
        let ws = t.ws.clone();
        async move { oc_workspace::ai_tokens::cli(&ws, &a).await }
    };
    let out = cli("create priya@acme.example --name Desk --days 30")
        .await
        .unwrap();
    let v: Value = serde_json::from_str(&out[out.find('{').unwrap()..]).unwrap();
    let auth = v["mcpServers"]["opencanvas"]["headers"]["Authorization"]
        .as_str()
        .unwrap();
    let tok = auth.strip_prefix("Bearer ").unwrap();
    assert_eq!(t.rpc(tok, "initialize", json!({})).await.0, 200);
    let l = cli("list priya@acme.example").await.unwrap();
    assert!(
        l.contains("Desk") && l.contains("read and write") && !l.contains(tok),
        "{l}"
    );
    let tid = l.split(' ').next().unwrap();
    cli(&format!("revoke priya@acme.example {tid}"))
        .await
        .unwrap();
    assert_eq!(cli("list priya@acme.example").await.unwrap(), "No tokens.");
    for bad in [
        "create priya@acme.example",
        "create no@acme.example --name x",
        "create priya@acme.example --name x --days soon",
        "what priya@acme.example",
    ] {
        assert!(cli(bad).await.is_err(), "{bad}");
    }

    let off = start_with(|c| c.ai_tokens = false).await;
    let c = owner(&off).await;
    assert_eq!(
        off.api("POST", "/me/ai-tokens", &c, json!({"name": "x"}))
            .await
            .0,
        403
    );
    assert_eq!(
        off.api("GET", "/me/ai-tokens", &c, json!({})).await.1["enabled"],
        false
    );
}

/// AP-13: an agent never does for someone what that person may not do.
#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
async fn an_agent_shares_only_what_the_person_asking_may_share() {
    let t = start().await;
    let priya = owner(&t).await;
    let (asha, asha_id) = t.member(&priya, "Asha Rao", "asha@acme.example").await;
    let (ravi, ravi_id) = t.member(&priya, "Ravi Shah", "ravi@acme.example").await;
    let agent = async |name: &str| {
        let (s, v) = t
            .api("POST", "/admin/agents", &priya, json!({"name": name}))
            .await;
        assert_eq!(s, 201, "{v}");
        let s = |k: &str| v[k].as_str().unwrap().to_string();
        (s("id"), s("key"))
    };
    let (bot, key) = agent("Report Agent").await;
    let (other, _) = agent("Other Agent").await;

    // Asha's private page, which both agents may change and share.
    let wid: String = sqlx::query_scalar("SELECT id FROM workspaces WHERE personal_owner = ?")
        .bind(&asha_id)
        .fetch_one(&t.ws.db.pool)
        .await
        .unwrap();
    let new = json!({"workspaceId": wid, "name": "Hiring plan"});
    let (_, v) = t.api("POST", "/canvases", &asha, new).await;
    let private = v["id"].as_str().unwrap().to_string();
    let path = format!("/canvases/{private}/shares");
    for a in [&bot, &other] {
        let to = json!({"principalKind": "user", "principalId": a, "role": "full"});
        assert_eq!(t.api("PUT", &path, &asha, to).await.0, 200);
    }
    // And a page the agent made for her.
    let made = json!({"title": "Pay review", "asker": asha_id});
    let made = t.tool(&key, "canvas_create", made).await.unwrap();
    let made = made["fileId"].as_str().unwrap().to_string();

    let share = async |file: &str, asker: Option<&str>| {
        let mut a = json!({"fileId": file, "people": [ravi_id], "role": "full"});
        if let Some(who) = asker {
            a["asker"] = json!(who);
        }
        t.tool(&key, "canvas_share", a).await
    };
    for file in [&private, &made] {
        for asker in [Some(ravi_id.as_str()), Some(&bot), Some(&other), None] {
            let r = share(file, asker).await;
            assert!(r.is_err(), "shared {file} for {asker:?}: {r:?}");
        }
        let open = format!("/canvases/{file}/launch");
        assert_ne!(t.api("POST", &open, &ravi, json!({})).await.0, 200);
    }
    // Naming itself, or another agent, is not naming a person.
    for asker in [&bot, &other] {
        let a = json!({"fileId": private, "asker": asker});
        let e = t.tool(&key, "canvas_read", a).await.unwrap_err();
        assert!(e.contains("person"), "{e}");
    }
    // Edit access is not enough to share; full access is.
    let to = json!({"principalKind": "user", "principalId": ravi_id, "role": "edit"});
    assert_eq!(t.api("PUT", &path, &asha, to).await.0, 200);
    assert!(share(&private, Some(&ravi_id)).await.is_err());
    share(&private, Some(&asha_id)).await.unwrap();

    // Its own page, made for nobody, is its to share.
    let own = json!({"title": "Nightly numbers"});
    let own = t.tool(&key, "canvas_create", own).await.unwrap();
    share(own["fileId"].as_str().unwrap(), None).await.unwrap();
}

/// AP-13: wrong keys from anywhere never lock out an app that is already connected, and a
/// limited request is told to wait, not that its token is bad.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_flood_of_wrong_keys_does_not_lock_anyone_out() {
    let t = start().await;
    let priya = owner(&t).await;
    let new = json!({"name": "Report Agent"});
    let (_, v) = t.api("POST", "/admin/agents", &priya, new).await;
    let key = v["key"].as_str().unwrap();
    let mut seen = std::collections::HashSet::new();
    for i in 0..60 {
        seen.insert(t.rpc(&format!("oca_bad{i}"), "ping", json!({})).await.0);
    }
    assert_eq!(seen, [401, 429].into(), "wrong keys, then too many of them");
    assert_eq!(t.rpc(key, "ping", json!({})).await.0, 429, "not 401");
}
