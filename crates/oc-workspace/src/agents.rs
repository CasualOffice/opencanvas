// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

//! Agents as users (docs/45 §5A, ADR-091): an account like a guest's, for an AI agent that runs
//! elsewhere, with a person who answers for it. It has no password and never signs in to the web
//! app; it reaches the canvases over MCP with a key that is exchanged here for a short token.
//!
//! Admin routes are under `/admin/agents`; the engine's callbacks are `/agents/*` and
//! `/files/{id}/shares`; the command line uses [`cli`].

use std::time::Duration;

use axum::body::Bytes;
use axum::extract::{OriginalUri, Path, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::Row;

use crate::Ws;
use crate::access::{Instance, Role};
use crate::auth::{Admin, Me};
use crate::callbacks::{create_beside, err, idem_get, idem_put, signed};
use crate::model;
use crate::util::{ApiError, ApiResult, clean_name, id, now_ms, sha256_hex};

/// Two keys may be valid at once, so one can be replaced without a gap.
const MAX_KEYS: i64 = 2;
const TOKEN_SECS: i64 = 15 * 60;
const SCOPES: &str = "canvas:read canvas:comment canvas:write canvas:create";
/// How far back an inbox goes for an agent that asks without a cursor.
const INBOX_DAYS: i64 = 30;
/// Set by the command line, so a running server notices within seconds.
const CHANGED: &str = "agents_changed";

pub fn router() -> Router<Ws> {
    Router::new()
        .route("/admin/agents", get(list_route).post(create_route))
        .route(
            "/admin/agents/{id}",
            axum::routing::patch(patch_route).delete(remove_route),
        )
        .route("/admin/agents/{id}/keys", post(key_route))
        .route("/admin/agents/{id}/keys/{key}", delete(revoke_route))
}

pub fn callbacks() -> Router<Ws> {
    Router::new()
        .route("/agents/token", post(token_cb))
        .route("/agents/inbox", post(inbox_cb))
        .route("/agents/people", post(people_cb))
        .route("/files/{id}/shares", post(shares_cb))
}

pub async fn is_agent(ws: &Ws, user: &str) -> Result<bool, sqlx::Error> {
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM agents WHERE user_id = ?")
        .bind(user)
        .fetch_one(&ws.db.pool)
        .await?;
    Ok(n > 0)
}

// ---------- accounts ----------

pub struct NewAgent {
    pub id: String,
    /// Shown once; only its hash is stored.
    pub key: String,
}

/// An active person (not an agent), who may answer for an agent or receive its pages.
async fn person(ws: &Ws, user: &str) -> anyhow::Result<bool> {
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM users WHERE id = ? AND status = 'active' AND id NOT IN (SELECT user_id FROM agents)")
        .bind(user)
        .fetch_one(&ws.db.pool)
        .await?;
    Ok(n > 0)
}

pub async fn create(
    ws: &Ws,
    name: &str,
    description: &str,
    responsible: &str,
) -> ApiResult<NewAgent> {
    let name = clean_name(name, 60);
    if name.is_empty() {
        return Err(ApiError::bad("NAME", "Give the agent a name."));
    }
    if !person(ws, responsible).await? {
        return Err(ApiError::bad(
            "RESPONSIBLE",
            "Choose an active person who answers for this agent.",
        ));
    }
    let uid = id("u_");
    let slug: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect();
    // `.invalid` can never receive mail (RFC 2606); the address only fills the unique column.
    let email = format!(
        "{}-{}@agents.invalid",
        slug.trim_matches('-'),
        &uid[uid.len() - 6..]
    );
    let now = now_ms();
    let mut tx = ws.db.pool.begin().await?;
    sqlx::query("INSERT INTO users (id, email, name, password_hash, role, status, color, created_at) VALUES (?, ?, ?, NULL, 'guest', 'active', ?, ?)")
        .bind(&uid)
        .bind(&email)
        .bind(&name)
        .bind(crate::auth::color_for(&uid))
        .bind(now)
        .execute(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO agents (user_id, responsible_id, description, created_at) VALUES (?, ?, ?, ?)",
    )
    .bind(&uid)
    .bind(responsible)
    .bind(clean_name(description, 400))
    .bind(now)
    .execute(&mut *tx)
    .await?;
    crate::setup::personal_space(ws, &mut tx, &uid, now).await?;
    tx.commit().await?;
    ws.acl.invalidate();
    tracing::info!(agent = %uid, "agent account created");
    let key = add_key(ws, &uid).await?.1;
    Ok(NewAgent { id: uid, key })
}

async fn known(ws: &Ws, agent: &str) -> ApiResult<()> {
    if is_agent(ws, agent).await? {
        Ok(())
    } else {
        Err(ApiError::not_found())
    }
}

/// A new key: `(key id, key)`.
pub async fn add_key(ws: &Ws, agent: &str) -> ApiResult<(String, String)> {
    known(ws, agent).await?;
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM agent_keys WHERE user_id = ?")
        .bind(agent)
        .fetch_one(&ws.db.pool)
        .await?;
    if n >= MAX_KEYS {
        return Err(ApiError::bad(
            "KEYS",
            "An agent has at most two keys. Revoke one first.",
        ));
    }
    let key = format!("oca_{}", crate::util::token(32));
    let kid = id("k_");
    sqlx::query("INSERT INTO agent_keys (id, key_hash, user_id, created_at) VALUES (?, ?, ?, ?)")
        .bind(&kid)
        .bind(sha256_hex(&key))
        .bind(agent)
        .bind(now_ms())
        .execute(&ws.db.pool)
        .await?;
    tracing::info!(agent, key = %kid, "agent key created");
    Ok((kid, key))
}

pub async fn revoke_key(ws: &Ws, agent: &str, key: &str) -> ApiResult<()> {
    let r = sqlx::query("DELETE FROM agent_keys WHERE id = ? AND user_id = ?")
        .bind(key)
        .bind(agent)
        .execute(&ws.db.pool)
        .await?;
    if r.rows_affected() == 0 {
        return Err(ApiError::not_found());
    }
    tracing::info!(agent, key, "agent key revoked");
    Ok(())
}

/// Canvases the agent may open now: their access changes with the agent.
fn reach(snap: &crate::access::Snapshot, agent: &str) -> Vec<String> {
    snap.canvases
        .keys()
        .filter(|c| snap.can_open(agent, c).is_some())
        .cloned()
        .collect()
}

pub async fn set_paused(ws: &Ws, agent: &str, paused: bool) -> ApiResult<()> {
    known(ws, agent).await?;
    let before = ws.acl.get(&ws.db).await?;
    let mut affected = reach(&before, agent);
    sqlx::query("UPDATE users SET status = ? WHERE id = ?")
        .bind(if paused { "suspended" } else { "active" })
        .bind(agent)
        .execute(&ws.db.pool)
        .await?;
    ws.acl.invalidate();
    let after = ws.acl.get(&ws.db).await?;
    affected.extend(reach(&after, agent));
    // The engine forgets what it knew at once, not when the token or its cache runs out.
    model::propagate(ws, before, &affected).await?;
    tracing::info!(agent, paused, "agent account changed");
    Ok(())
}

/// Removes an agent: keys and access go, its pages move to the responsible person's own space
/// with everyone else's access unchanged. The name stays on what it wrote (versions, comments).
pub async fn remove(ws: &Ws, agent: &str) -> ApiResult<()> {
    let heir: String = sqlx::query_scalar("SELECT responsible_id FROM agents WHERE user_id = ?")
        .bind(agent)
        .fetch_optional(&ws.db.pool)
        .await?
        .ok_or_else(ApiError::not_found)?;
    let space = "SELECT id FROM workspaces WHERE personal_owner = ?";
    let from: Option<String> = sqlx::query_scalar(space)
        .bind(agent)
        .fetch_optional(&ws.db.pool)
        .await?;
    let to: Option<String> = sqlx::query_scalar(space)
        .bind(&heir)
        .fetch_optional(&ws.db.pool)
        .await?;
    let before = ws.acl.get(&ws.db).await?;
    let affected = reach(&before, agent);
    let mut tx = ws.db.pool.begin().await?;
    if let (Some(from), Some(to)) = (&from, &to) {
        for sql in [
            "UPDATE canvases SET workspace_id = ? WHERE workspace_id = ?",
            "UPDATE folders SET workspace_id = ? WHERE workspace_id = ?",
        ] {
            sqlx::query(sql)
                .bind(to)
                .bind(from)
                .execute(&mut *tx)
                .await?;
        }
        sqlx::query("DELETE FROM workspaces WHERE id = ?")
            .bind(from)
            .execute(&mut *tx)
            .await?;
    }
    // Pages it made in shared places stay there; the responsible person answers for them.
    let made: Vec<String> = sqlx::query_scalar("SELECT id FROM canvases WHERE created_by = ?")
        .bind(agent)
        .fetch_all(&mut *tx)
        .await?;
    for c in &made {
        sqlx::query("DELETE FROM shares WHERE object_kind = 'canvas' AND object_id = ? AND principal_kind = 'user' AND principal_id = ?")
            .bind(c)
            .bind(&heir)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO shares (object_kind, object_id, principal_kind, principal_id, role) VALUES ('canvas', ?, 'user', ?, 'full')")
            .bind(c)
            .bind(&heir)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("UPDATE canvases SET created_by = ? WHERE created_by = ?")
        .bind(&heir)
        .bind(agent)
        .execute(&mut *tx)
        .await?;
    for sql in [
        "DELETE FROM agent_keys WHERE user_id = ?",
        "DELETE FROM shares WHERE principal_kind = 'user' AND principal_id = ?",
        "DELETE FROM workspace_members WHERE principal_kind = 'user' AND principal_id = ?",
        "DELETE FROM team_members WHERE user_id = ?",
        "DELETE FROM notifications WHERE user_id = ?",
        "UPDATE users SET status = 'suspended' WHERE id = ?",
    ] {
        sqlx::query(sql).bind(agent).execute(&mut *tx).await?;
    }
    sqlx::query("UPDATE agents SET removed_at = ? WHERE user_id = ?")
        .bind(now_ms())
        .bind(agent)
        .execute(&mut *tx)
        .await?;
    tx.commit().await?;
    model::propagate(ws, before, &affected).await?;
    tracing::info!(agent, pages = made.len(), "agent account removed");
    Ok(())
}

pub async fn list(ws: &Ws) -> ApiResult<Vec<Value>> {
    let rows = sqlx::query("SELECT a.user_id, u.name, u.status, a.description, a.responsible_id, r.name, a.created_at FROM agents a JOIN users u ON u.id = a.user_id LEFT JOIN users r ON r.id = a.responsible_id WHERE a.removed_at IS NULL ORDER BY u.name")
        .fetch_all(&ws.db.pool)
        .await?;
    let keys = sqlx::query(
        "SELECT id, user_id, created_at, last_used_at FROM agent_keys ORDER BY created_at",
    )
    .fetch_all(&ws.db.pool)
    .await?;
    let mut out = Vec::new();
    for r in rows {
        let uid: String = r.try_get(0)?;
        let status: String = r.try_get(2)?;
        let mut mine = Vec::new();
        for k in &keys {
            if k.try_get::<String, _>(1)? == uid {
                mine.push(json!({"id": k.try_get::<String, _>(0)?,
                    "createdAt": k.try_get::<i64, _>(2)?,
                    "lastUsedAt": k.try_get::<Option<i64>, _>(3)?}));
            }
        }
        out.push(json!({
            "id": uid, "name": r.try_get::<String, _>(1)?, "paused": status != "active",
            "description": r.try_get::<String, _>(3)?,
            "responsible": {"id": r.try_get::<String, _>(4)?, "name": r.try_get::<Option<String>, _>(5)?},
            "createdAt": r.try_get::<i64, _>(6)?, "keys": mine,
        }));
    }
    Ok(out)
}

// ---------- admin API ----------

async fn list_route(State(ws): State<Ws>, Admin(_): Admin) -> ApiResult<Json<Value>> {
    Ok(Json(
        json!({"agents": list(&ws).await?, "mcpUrl": mcp_url(&ws).await}),
    ))
}

/// The address AI apps and the links they are given use. Without a public address: this machine,
/// as in the engine's own host entry (`host_toml`).
async fn address(ws: &Ws) -> String {
    let base = ws.public_base().await;
    if !base.is_empty() {
        return base;
    }
    let port = ws.cfg.bind.rsplit(':').next().unwrap_or("8080");
    format!("http://localhost:{port}")
}

/// The address an agent connects to.
pub(crate) async fn mcp_url(ws: &Ws) -> String {
    format!("{}/mcp/{}", address(ws).await, ws.cfg.host_id)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateBody {
    name: String,
    #[serde(default)]
    description: String,
    /// Default: the admin who creates it.
    responsible_id: Option<String>,
}

async fn create_route(
    State(ws): State<Ws>,
    Admin(me): Admin,
    Json(b): Json<CreateBody>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let who = b.responsible_id.as_deref().unwrap_or(&me.id);
    let a = create(&ws, &b.name, &b.description, who).await?;
    Ok((
        StatusCode::CREATED,
        Json(json!({"id": a.id, "key": a.key, "mcpUrl": mcp_url(&ws).await})),
    ))
}

#[derive(Deserialize)]
struct PatchBody {
    paused: bool,
}

async fn patch_route(
    State(ws): State<Ws>,
    Admin(_): Admin,
    Path(aid): Path<String>,
    Json(b): Json<PatchBody>,
) -> ApiResult<Json<Value>> {
    still_here(&ws, &aid).await?;
    set_paused(&ws, &aid, b.paused).await?;
    Ok(Json(json!({"ok": true})))
}

async fn remove_route(
    State(ws): State<Ws>,
    Admin(_): Admin,
    Path(aid): Path<String>,
) -> ApiResult<StatusCode> {
    still_here(&ws, &aid).await?;
    remove(&ws, &aid).await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn key_route(
    State(ws): State<Ws>,
    Admin(_): Admin,
    Path(aid): Path<String>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    still_here(&ws, &aid).await?;
    let (kid, key) = add_key(&ws, &aid).await?;
    Ok((StatusCode::CREATED, Json(json!({"id": kid, "key": key}))))
}

async fn revoke_route(
    State(ws): State<Ws>,
    Admin(_): Admin,
    Path((aid, kid)): Path<(String, String)>,
) -> ApiResult<StatusCode> {
    revoke_key(&ws, &aid, &kid).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// A removed agent cannot be brought back or given keys.
async fn still_here(ws: &Ws, agent: &str) -> ApiResult<()> {
    let n: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM agents WHERE user_id = ? AND removed_at IS NULL")
            .bind(agent)
            .fetch_one(&ws.db.pool)
            .await?;
    if n == 0 {
        return Err(ApiError::not_found());
    }
    Ok(())
}

// ---------- the engine's callbacks ----------

fn db_error(e: impl std::fmt::Display) -> Response {
    tracing::error!(error = %e, "agent callback failed");
    err(StatusCode::INTERNAL_SERVER_ERROR, "db")
}

/// Checks the signature and reads the body.
#[allow(clippy::result_large_err)]
fn read<B: serde::de::DeserializeOwned>(
    ws: &Ws,
    h: &HeaderMap,
    method: &Method,
    uri: &OriginalUri,
    body: &Bytes,
) -> Result<B, Response> {
    if !signed(ws, h, method, uri, body) {
        return Err(err(StatusCode::UNAUTHORIZED, "bad signature"));
    }
    serde_json::from_slice(body).map_err(|_| err(StatusCode::BAD_REQUEST, "expected JSON"))
}

/// The active agent `user`, as the person who acts; `None` for anyone else.
async fn acting(ws: &Ws, user: &str) -> anyhow::Result<Option<Me>> {
    let row = sqlx::query("SELECT u.id, u.name, u.email, u.color FROM users u JOIN agents a ON a.user_id = u.id WHERE u.id = ? AND u.status = 'active'")
        .bind(user)
        .fetch_optional(&ws.db.pool)
        .await?;
    let Some(r) = row else { return Ok(None) };
    Ok(Some(Me {
        id: r.try_get(0)?,
        name: r.try_get(1)?,
        email: r.try_get(2)?,
        role: Instance::Guest,
        color: r.try_get(3)?,
        session_hash: String::new(),
    }))
}

#[derive(Deserialize)]
struct TokenQ {
    key: String,
    audience: String,
}

/// `POST /agents/token {key, audience}`: the short-lived MCP token behind an agent's key or a
/// person's own token.
async fn token_cb(
    State(ws): State<Ws>,
    method: Method,
    uri: OriginalUri,
    h: HeaderMap,
    body: Bytes,
) -> Response {
    let q: TokenQ = match read(&ws, &h, &method, &uri, &body) {
        Ok(q) => q,
        Err(r) => return r,
    };
    let host = &ws.cfg.host_id;
    if !q.audience.ends_with(&format!("/mcp/{host}")) {
        return err(StatusCode::BAD_REQUEST, "wrong audience");
    }
    let now = now_ms();
    let mut claims = json!({"iss": host, "aud": q.audience, "iat": now / 1000,
        "exp": now / 1000 + TOKEN_SECS, "role": "edit"});
    let set = if q.key.starts_with(crate::ai_tokens::PREFIX) {
        let t = match crate::ai_tokens::find(&ws, &q.key).await {
            Ok(Some(t)) => t,
            Ok(None) => return err(StatusCode::UNAUTHORIZED, "unknown key"),
            Err(e) => return db_error(e),
        };
        claims["exp"] = json!((now / 1000 + TOKEN_SECS).min(t.expires_at / 1000));
        json!({"sub": t.user, "name": t.user_name, "client_id": t.id, "client_name": t.app,
            "scope": if t.read_only { "canvas:read" } else { SCOPES }})
    } else {
        let row = sqlx::query("SELECT k.id, u.id, u.name FROM agent_keys k JOIN users u ON u.id = k.user_id JOIN agents a ON a.user_id = u.id WHERE k.key_hash = ? AND u.status = 'active' AND a.removed_at IS NULL")
            .bind(sha256_hex(&q.key))
            .fetch_optional(&ws.db.pool)
            .await;
        let row = match row {
            Ok(Some(r)) => r,
            Ok(None) => return err(StatusCode::UNAUTHORIZED, "unknown key"),
            Err(e) => return db_error(e),
        };
        let get = |i: usize| row.try_get::<String, _>(i).unwrap_or_default();
        let (kid, uid, name) = (get(0), get(1), get(2));
        let _ = sqlx::query("UPDATE agent_keys SET last_used_at = ? WHERE id = ?")
            .bind(now)
            .bind(&kid)
            .execute(&ws.db.pool)
            .await;
        json!({"sub": uid, "name": name, "client_id": format!("agent:{uid}"),
            "client_name": name, "agent": true, "scope": SCOPES})
    };
    for (k, v) in set.as_object().into_iter().flatten() {
        claims[k.as_str()] = v.clone();
    }
    let token =
        jsonwebtoken::EncodingKey::from_secret(ws.secrets.host_secret.as_bytes()).and_then(|key| {
            let head = jsonwebtoken::Header::new(jsonwebtoken::Algorithm::HS256);
            jsonwebtoken::encode(&head, &claims, &key)
        });
    match token {
        Ok(t) => Json(json!({"token": t, "expiresIn": TOKEN_SECS})).into_response(),
        Err(e) => db_error(e),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct InboxQ {
    user_id: String,
    since: Option<String>,
    limit: Option<i64>,
}

/// `POST /agents/inbox {userId, since?, limit}`: mentions and shares from people, oldest first.
/// What another agent did is left out, so two agents cannot keep each other busy.
async fn inbox_cb(
    State(ws): State<Ws>,
    method: Method,
    uri: OriginalUri,
    h: HeaderMap,
    body: Bytes,
) -> Response {
    let q: InboxQ = match read(&ws, &h, &method, &uri, &body) {
        Ok(q) => q,
        Err(r) => return r,
    };
    match inbox(&ws, &q).await {
        Ok(Some(v)) => Json(v).into_response(),
        Ok(None) => err(StatusCode::FORBIDDEN, "not an active agent"),
        Err(e) => db_error(e),
    }
}

async fn inbox(ws: &Ws, q: &InboxQ) -> anyhow::Result<Option<Value>> {
    if acting(ws, &q.user_id).await?.is_none() {
        return Ok(None);
    }
    // The cursor is `<time>.<id>` of the last item seen.
    let start = (now_ms() - INBOX_DAYS * 86_400_000, String::new());
    let (at, last) = q
        .since
        .as_deref()
        .and_then(|s| s.split_once('.'))
        .and_then(|(t, i)| Some((t.parse::<i64>().ok()?, i.to_string())))
        .unwrap_or(start);
    let limit = q.limit.unwrap_or(30).clamp(1, 100);
    let rows = sqlx::query("SELECT n.id, n.kind, n.canvas_id, n.block_id, n.by_user, n.excerpt, n.at, c.name, u.name FROM notifications n JOIN canvases c ON c.id = n.canvas_id JOIN users u ON u.id = n.by_user WHERE n.user_id = ? AND n.by_user <> ? AND n.by_user NOT IN (SELECT user_id FROM agents) AND (n.at > ? OR (n.at = ? AND n.id > ?)) ORDER BY n.at, n.id LIMIT ?")
        .bind(&q.user_id)
        .bind(&q.user_id)
        .bind(at)
        .bind(at)
        .bind(&last)
        .bind(limit)
        .fetch_all(&ws.db.pool)
        .await?;
    let snap = ws.acl.get(&ws.db).await?;
    let base = ws.public_base().await;
    let mut items = Vec::new();
    let mut cursor = q.since.clone();
    for r in &rows {
        let (nid, canvas): (String, String) = (r.try_get(0)?, r.try_get(2)?);
        let at: i64 = r.try_get(6)?;
        cursor = Some(format!("{at}.{nid}"));
        // Access may have been taken away since.
        if snap.can_open(&q.user_id, &canvas).is_none() {
            continue;
        }
        items.push(json!({
            "kind": r.try_get::<String, _>(1)?, "fileId": canvas,
            "blockId": r.try_get::<Option<String>, _>(3)?,
            "asker": r.try_get::<String, _>(4)?, "askerName": r.try_get::<String, _>(8)?,
            "text": r.try_get::<String, _>(5)?, "at": crate::util::rfc3339(at),
            "title": r.try_get::<String, _>(7)?, "url": format!("{base}/ws/c/{canvas}"),
        }));
    }
    Ok(Some(json!({"items": items, "cursor": cursor,
        "more": rows.len() as i64 == limit})))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PeopleQ {
    user_id: String,
    q: String,
}

/// `POST /agents/people {userId, q}`: ids of people by name, or by their whole e-mail address.
/// Addresses are never answered, so the directory cannot be copied out through an agent.
async fn people_cb(
    State(ws): State<Ws>,
    method: Method,
    uri: OriginalUri,
    h: HeaderMap,
    body: Bytes,
) -> Response {
    let q: PeopleQ = match read(&ws, &h, &method, &uri, &body) {
        Ok(q) => q,
        Err(r) => return r,
    };
    let found = async {
        if acting(&ws, &q.user_id).await?.is_none() {
            return anyhow::Ok(None);
        }
        let text = q.q.trim().to_lowercase();
        let like = format!("%{}%", text.replace(['%', '_', '\\'], ""));
        let rows = sqlx::query("SELECT id, name FROM users WHERE status = 'active' AND id NOT IN (SELECT user_id FROM agents) AND (LOWER(name) LIKE ? OR email = ?) ORDER BY name LIMIT 10")
            .bind(if like == "%%" { "" } else { &like })
            .bind(&text)
            .fetch_all(&ws.db.pool)
            .await?;
        let mut people = Vec::new();
        for r in rows {
            people.push(
                json!({"id": r.try_get::<String, _>(0)?, "name": r.try_get::<String, _>(1)?}),
            );
        }
        Ok(Some(people))
    };
    match found.await {
        Ok(Some(p)) => Json(json!({"people": p})).into_response(),
        Ok(None) => err(StatusCode::FORBIDDEN, "not an active agent"),
        Err(e) => db_error(e),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct SharesQ {
    user_id: String,
    asker: Option<String>,
    people: Vec<String>,
    role: String,
}

/// `POST /files/{id}/shares {userId, asker, people, role}`: an agent gives people access to a page
/// that both it and the person asking have full access to. Never lowers anyone's access, and never reaches outside the organisation.
async fn shares_cb(
    State(ws): State<Ws>,
    Path(fid): Path<String>,
    method: Method,
    uri: OriginalUri,
    h: HeaderMap,
    body: Bytes,
) -> Response {
    let q: SharesQ = match read(&ws, &h, &method, &uri, &body) {
        Ok(q) => q,
        Err(r) => return r,
    };
    let Some(role) = Role::parse(&q.role) else {
        return err(
            StatusCode::BAD_REQUEST,
            "role is view, comment, edit or full",
        );
    };
    let me = match acting(&ws, &q.user_id).await {
        Ok(Some(m)) => m,
        Ok(None) => return err(StatusCode::FORBIDDEN, "not an active agent"),
        Err(e) => return db_error(e),
    };
    let snap = match ws.acl.get(&ws.db).await {
        Ok(s) => s,
        Err(e) => return db_error(e),
    };
    if snap.can_open(&me.id, &fid) != Some(Role::Full) {
        return err(
            StatusCode::FORBIDDEN,
            "you can only share pages you have full access to",
        );
    }
    // It never shares for someone who could not do it themselves (AP-13). For nobody, only a page
    // of its own that it made for nobody.
    let may = match &q.asker {
        Some(a) => person(&ws, a)
            .await
            .map(|p| p && snap.can_open(a, &fid) == Some(Role::Full)),
        None => its_own(&ws, &me.id, &fid).await,
    };
    match may {
        Ok(true) => {}
        Ok(false) if q.asker.is_some() => {
            return err(
                StatusCode::FORBIDDEN,
                "the person asking needs full access to share this page",
            );
        }
        Ok(false) => {
            return err(
                StatusCode::FORBIDDEN,
                "ASKER_REQUIRED: say who asked for this, as asker",
            );
        }
        Err(e) => return db_error(e),
    }
    // All or nothing: one wrong id must not leave the page half shared.
    for u in &q.people {
        match person(&ws, u).await {
            Ok(true) => {}
            Ok(false) => {
                return err(
                    StatusCode::BAD_REQUEST,
                    &format!("no such person: {}", u.chars().take(80).collect::<String>()),
                );
            }
            Err(e) => return db_error(e),
        }
    }
    let mut shared = Vec::new();
    for u in &q.people {
        if snap.can_open(u, &fid).is_some_and(|r| r >= role) {
            continue;
        }
        if let Err(e) = give(&ws, &me, &fid, u, role).await {
            return db_error(format!("{e:?}"));
        }
        shared.push(u);
    }
    let url = format!("{}/ws/c/{fid}", ws.public_base().await);
    Json(json!({"shared": shared, "url": url})).into_response()
}

/// Whether `canvas` is in the agent's own space, made by it, with nobody else in charge of it.
async fn its_own(ws: &Ws, agent: &str, canvas: &str) -> anyhow::Result<bool> {
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM canvases c JOIN workspaces w ON w.id = c.workspace_id WHERE c.id = ? AND c.created_by = ? AND w.personal_owner = ? AND NOT EXISTS (SELECT 1 FROM shares s WHERE s.object_kind = 'canvas' AND s.object_id = c.id AND s.role = 'full' AND NOT (s.principal_kind = 'user' AND s.principal_id = ?))")
        .bind(canvas)
        .bind(agent)
        .bind(agent)
        .bind(agent)
        .fetch_one(&ws.db.pool)
        .await?;
    Ok(n > 0)
}

/// Access for one person, with the notification and e-mail any share sends.
async fn give(ws: &Ws, by: &Me, canvas: &str, user: &str, role: Role) -> ApiResult<()> {
    let b = crate::api_files::ShareBody {
        principal_kind: "user".into(),
        principal_id: user.into(),
        role: Some(role.as_str().into()),
    };
    crate::api_files::set_share(ws, by, "canvas", canvas, &b, vec![canvas.to_string()]).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PageQ {
    name: Option<String>,
    user_id: Option<String>,
    parent_file_id: Option<String>,
    share_with: Option<String>,
}

/// `POST /files` without a callback token (docs/45 §4.2): a page made over MCP. It lands next to
/// `parentFileId`, else in the person's own space; the person an agent made it for gets full
/// access and is told. The signature was checked.
pub(crate) async fn create_page(ws: &Ws, h: &HeaderMap, body: &Bytes) -> Response {
    let Ok(q) = serde_json::from_slice::<PageQ>(body) else {
        return err(StatusCode::BAD_REQUEST, "expected JSON");
    };
    match page(ws, h, &q).await {
        Ok(r) => r,
        Err(e) => db_error(e),
    }
}

async fn page(ws: &Ws, h: &HeaderMap, q: &PageQ) -> anyhow::Result<Response> {
    let Some(user) = q.user_id.as_deref() else {
        return Ok(err(StatusCode::BAD_REQUEST, "userId is required"));
    };
    let agent = acting(ws, user).await?;
    if agent.is_none() && !person(ws, user).await? {
        return Ok(err(StatusCode::FORBIDDEN, "no such active person"));
    }
    if let Some(u) = &q.share_with {
        if agent.is_none() {
            return Ok(err(
                StatusCode::BAD_REQUEST,
                "only agents make pages for someone",
            ));
        }
        if !person(ws, u).await? {
            return Ok(err(StatusCode::BAD_REQUEST, "no such person: asker"));
        }
    }
    let answer = |body: String| {
        (
            StatusCode::CREATED,
            [(header::CONTENT_TYPE, "application/json")],
            body,
        )
            .into_response()
    };
    let key = h
        .get("idempotency-key")
        .and_then(|v| v.to_str().ok())
        .map(|k| format!("page:{user}:{}", k.chars().take(64).collect::<String>()));
    if let Some(k) = &key
        && let Some(prev) = idem_get(ws, k).await
    {
        return Ok(answer(prev));
    }
    let name = clean_name(q.name.as_deref().unwrap_or(""), 200);
    let name = if name.is_empty() { "Untitled" } else { &name };
    let nid = match &q.parent_file_id {
        Some(p) => {
            let snap = ws.acl.get(&ws.db).await?;
            let Some(parent) = model::canvas(ws, p).await? else {
                return Ok(err(StatusCode::BAD_REQUEST, "no such parent page"));
            };
            if snap.can_open(user, p).is_none_or(|r| r < Role::Edit) {
                return Ok(err(StatusCode::FORBIDDEN, "read only"));
            }
            let nid = create_beside(ws, &parent, name, "document", user).await?;
            sqlx::query("DELETE FROM shares WHERE object_kind = 'canvas' AND object_id = ? AND principal_kind = 'user' AND principal_id = ?")
                .bind(&nid)
                .bind(user)
                .execute(&ws.db.pool)
                .await?;
            sqlx::query("INSERT INTO shares (object_kind, object_id, principal_kind, principal_id, role) VALUES ('canvas', ?, 'user', ?, 'full')")
                .bind(&nid)
                .bind(user)
                .execute(&ws.db.pool)
                .await?;
            nid
        }
        None => {
            let space: Option<String> =
                sqlx::query_scalar("SELECT id FROM workspaces WHERE personal_owner = ?")
                    .bind(user)
                    .fetch_optional(&ws.db.pool)
                    .await?;
            let Some(space) = space else {
                return Ok(err(StatusCode::BAD_REQUEST, "this person has no own space"));
            };
            let (nid, now) = (id("c_"), now_ms());
            sqlx::query("INSERT INTO canvases (id, workspace_id, name, ftype, created_by, created_at, updated_at, updated_by) VALUES (?, ?, ?, 'document', ?, ?, ?, ?)")
                .bind(&nid)
                .bind(&space)
                .bind(name)
                .bind(user)
                .bind(now)
                .bind(now)
                .bind(user)
                .execute(&ws.db.pool)
                .await?;
            nid
        }
    };
    ws.acl.invalidate();
    if let (Some(me), Some(asker)) = (&agent, &q.share_with) {
        give(ws, me, &nid, asker, Role::Full)
            .await
            .map_err(|e| anyhow::anyhow!("sharing with the asker: {}", e.message))?;
    }
    let url = format!("{}/ws/c/{nid}", address(ws).await);
    let out = json!({"fileId": nid, "url": url}).to_string();
    if let Some(k) = &key {
        idem_put(ws, k, &out).await;
    }
    Ok(answer(out))
}

// ---------- command line ----------

/// Notices changes the command line made in another process.
pub fn watch(ws: Ws) {
    tokio::spawn(async move {
        let mut seen = ws.db.meta(CHANGED).await.ok().flatten();
        let mut every = tokio::time::interval(Duration::from_secs(5));
        loop {
            every.tick().await;
            if let Ok(now) = ws.db.meta(CHANGED).await
                && now != seen
            {
                seen = now;
                ws.acl.invalidate();
            }
        }
    });
}

const USAGE: &str = "usage: opencanvas-workspace admin agent list
       opencanvas-workspace admin agent create --name <name> --responsible <email> [--description <text>]
       opencanvas-workspace admin agent key <agent id>
       opencanvas-workspace admin agent revoke-key <agent id> <key id>
       opencanvas-workspace admin agent pause | resume | remove <agent id>";

/// `admin agent …`: the text to print.
pub async fn cli(ws: &Ws, args: &[String]) -> anyhow::Result<String> {
    let flag = |n: &str| {
        let i = args.iter().position(|a| a == n)?;
        args.get(i + 1).map(String::as_str)
    };
    let arg = |i: usize| {
        args.get(i)
            .map(String::as_str)
            .ok_or_else(|| anyhow::anyhow!(USAGE))
    };
    let say = |e: ApiError| anyhow::anyhow!("{}", e.message);
    let cmd = arg(0)?;
    if !["list", "create"].contains(&cmd) {
        still_here(ws, arg(1)?)
            .await
            .map_err(|_| anyhow::anyhow!("no agent with that id; see: admin agent list"))?;
    }
    let out = match cmd {
        "list" => {
            let agents = list(ws).await.map_err(say)?;
            if agents.is_empty() {
                return Ok("No agents.".into());
            }
            let text = |v: &Value| v.as_str().unwrap_or("?").to_string();
            let mut lines = Vec::new();
            for a in &agents {
                lines.push(format!(
                    "{}  {}  {}  responsible: {}",
                    text(&a["id"]),
                    text(&a["name"]),
                    if a["paused"] == true {
                        "paused"
                    } else {
                        "active"
                    },
                    text(&a["responsible"]["name"]),
                ));
                for k in a["keys"].as_array().into_iter().flatten() {
                    let used = k["lastUsedAt"].as_i64().map(crate::util::rfc3339);
                    lines.push(format!(
                        "    key {}  last used: {}",
                        text(&k["id"]),
                        used.as_deref().unwrap_or("never")
                    ));
                }
            }
            return Ok(lines.join("\n"));
        }
        "create" => {
            let (Some(name), Some(email)) = (flag("--name"), flag("--responsible")) else {
                anyhow::bail!(USAGE);
            };
            let email = crate::auth::normalize_email(email)
                .ok_or_else(|| anyhow::anyhow!("not an e-mail address"))?;
            let who: Option<String> = sqlx::query_scalar("SELECT id FROM users WHERE email = ?")
                .bind(&email)
                .fetch_optional(&ws.db.pool)
                .await?;
            let who = who.ok_or_else(|| anyhow::anyhow!("no account with that e-mail"))?;
            let a = create(ws, name, flag("--description").unwrap_or(""), &who)
                .await
                .map_err(say)?;
            format!(
                "Created agent {}.\nMCP address: {}\nKey (shown once): {}",
                a.id,
                mcp_url(ws).await,
                a.key
            )
        }
        "key" => {
            let (kid, key) = add_key(ws, arg(1)?).await.map_err(say)?;
            format!("Key {kid} (shown once): {key}")
        }
        "revoke-key" => {
            revoke_key(ws, arg(1)?, arg(2)?).await.map_err(say)?;
            "Key revoked. It stops working within a minute.".into()
        }
        "pause" | "resume" => {
            set_paused(ws, arg(1)?, cmd == "pause").await.map_err(say)?;
            format!("Agent {cmd}d.")
        }
        "remove" => {
            remove(ws, arg(1)?).await.map_err(say)?;
            "Agent removed. Its pages now belong to the person responsible for it.".into()
        }
        _ => anyhow::bail!(USAGE),
    };
    ws.db.set_meta(CHANGED, &crate::util::token(8)).await?;
    Ok(out)
}
