// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

//! Personal tokens (docs/45 §5.1, ADR-093): a person puts one in the configuration of their own
//! AI app, which then works over MCP as that person, with no more access than they have. The
//! token is exchanged like an agent's key (`agents::token_cb`), so the engine only ever sees
//! 15-minute tokens. People manage theirs under `/me/ai-tokens`; the command line uses [`cli`].

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{delete, get};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{Value, json};
use sqlx::Row;

use crate::Ws;
use crate::auth::Me;
use crate::util::{ApiError, ApiResult, clean_name, id, now_ms, sha256_hex};

pub const PREFIX: &str = "ocp_";
const MAX_PER_PERSON: i64 = 10;
const DEFAULT_DAYS: i64 = 90;
const MAX_DAYS: i64 = 365;
const DAY_MS: i64 = 86_400_000;

pub fn router() -> Router<Ws> {
    Router::new()
        .route("/me/ai-tokens", get(list_route).post(create_route))
        .route("/me/ai-tokens/{id}", delete(revoke_route))
}

pub struct NewToken {
    pub id: String,
    /// Shown once; only its hash is stored.
    pub token: String,
    pub expires_at: i64,
}

pub async fn create(
    ws: &Ws,
    user: &str,
    name: &str,
    read_only: bool,
    days: Option<i64>,
) -> ApiResult<NewToken> {
    if !ws.cfg.ai_tokens {
        return Err(ApiError::forbidden(
            "Personal tokens are turned off on this server.",
        ));
    }
    let name = clean_name(name, 60);
    if name.is_empty() {
        return Err(ApiError::bad("NAME", "Name the app that will use it."));
    }
    let days = days.unwrap_or(DEFAULT_DAYS);
    if !(1..=MAX_DAYS).contains(&days) {
        return Err(ApiError::bad("DAYS", "A token lasts 1 to 365 days."));
    }
    let now = now_ms();
    let n: i64 = sqlx::query_scalar("SELECT COUNT(*) FROM ai_tokens WHERE user_id = ?")
        .bind(user)
        .fetch_one(&ws.db.pool)
        .await?;
    if n >= MAX_PER_PERSON {
        return Err(ApiError::bad(
            "TOKENS",
            "You have 10 tokens. Remove one first.",
        ));
    }
    let t = NewToken {
        id: id("t_"),
        token: format!("{PREFIX}{}", crate::util::token(32)),
        expires_at: now + days * DAY_MS,
    };
    sqlx::query("INSERT INTO ai_tokens (id, token_hash, user_id, name, read_only, created_at, expires_at) VALUES (?, ?, ?, ?, ?, ?, ?)")
        .bind(&t.id)
        .bind(sha256_hex(&t.token))
        .bind(user)
        .bind(&name)
        .bind(i64::from(read_only))
        .bind(now)
        .bind(t.expires_at)
        .execute(&ws.db.pool)
        .await?;
    tracing::info!(user, token = %t.id, "personal AI token created");
    Ok(t)
}

pub async fn revoke(ws: &Ws, user: &str, tid: &str) -> ApiResult<()> {
    let r = sqlx::query("DELETE FROM ai_tokens WHERE id = ? AND user_id = ?")
        .bind(tid)
        .bind(user)
        .execute(&ws.db.pool)
        .await?;
    if r.rows_affected() == 0 {
        return Err(ApiError::not_found());
    }
    tracing::info!(user, token = tid, "personal AI token removed");
    Ok(())
}

/// All of a person's tokens end when they are signed out everywhere, suspended, or get a new
/// password.
pub async fn revoke_all(ws: &Ws, user: &str) -> Result<(), sqlx::Error> {
    sqlx::query("DELETE FROM ai_tokens WHERE user_id = ?")
        .bind(user)
        .execute(&ws.db.pool)
        .await?;
    Ok(())
}

pub async fn list(ws: &Ws, user: &str) -> ApiResult<Vec<Value>> {
    let rows = sqlx::query("SELECT id, name, read_only, created_at, expires_at, last_used_at FROM ai_tokens WHERE user_id = ? ORDER BY created_at")
        .bind(user)
        .fetch_all(&ws.db.pool)
        .await?;
    let now = now_ms();
    rows.iter()
        .map(|r| {
            let expires: i64 = r.try_get(4)?;
            Ok(json!({
                "id": r.try_get::<String, _>(0)?,
                "name": r.try_get::<String, _>(1)?,
                "readOnly": r.try_get::<i64, _>(2)? != 0,
                "createdAt": r.try_get::<i64, _>(3)?,
                "expiresAt": expires,
                "expired": expires <= now,
                "lastUsedAt": r.try_get::<Option<i64>, _>(5)?,
            }))
        })
        .collect()
}

/// Who a token acts for.
pub struct Bearer {
    pub id: String,
    pub user: String,
    pub user_name: String,
    /// The app, as the person named it.
    pub app: String,
    pub read_only: bool,
    pub expires_at: i64,
}

/// The active person behind a token that is still valid.
pub async fn find(ws: &Ws, token: &str) -> Result<Option<Bearer>, sqlx::Error> {
    if !ws.cfg.ai_tokens {
        return Ok(None);
    }
    let now = now_ms();
    let row = sqlx::query("SELECT t.id, u.id, u.name, t.name, t.read_only, t.expires_at FROM ai_tokens t JOIN users u ON u.id = t.user_id WHERE t.token_hash = ? AND t.expires_at > ? AND u.status = 'active'")
        .bind(sha256_hex(token))
        .bind(now)
        .fetch_optional(&ws.db.pool)
        .await?;
    let Some(r) = row else { return Ok(None) };
    let b = Bearer {
        id: r.try_get(0)?,
        user: r.try_get(1)?,
        user_name: r.try_get(2)?,
        app: r.try_get(3)?,
        read_only: r.try_get::<i64, _>(4)? != 0,
        expires_at: r.try_get(5)?,
    };
    sqlx::query("UPDATE ai_tokens SET last_used_at = ? WHERE id = ?")
        .bind(now)
        .bind(&b.id)
        .execute(&ws.db.pool)
        .await?;
    Ok(Some(b))
}

/// What to paste into an AI app: the usual `mcpServers` entry.
fn config(url: &str, token: &str) -> Value {
    json!({"mcpServers": {"opencanvas": {
        "type": "http", "url": url, "headers": {"Authorization": format!("Bearer {token}")}}}})
}

// ---------- routes ----------

async fn list_route(State(ws): State<Ws>, me: Me) -> ApiResult<Json<Value>> {
    Ok(Json(json!({
        "enabled": ws.cfg.ai_tokens,
        "mcpUrl": crate::agents::mcp_url(&ws).await,
        "tokens": list(&ws, &me.id).await?,
    })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreateBody {
    name: String,
    #[serde(default)]
    read_only: bool,
    days: Option<i64>,
}

async fn create_route(
    State(ws): State<Ws>,
    me: Me,
    Json(b): Json<CreateBody>,
) -> ApiResult<(StatusCode, Json<Value>)> {
    let t = create(&ws, &me.id, &b.name, b.read_only, b.days).await?;
    let url = crate::agents::mcp_url(&ws).await;
    Ok((
        StatusCode::CREATED,
        Json(json!({
            "id": t.id, "token": t.token, "expiresAt": t.expires_at, "mcpUrl": url,
            "config": config(&url, &t.token),
        })),
    ))
}

async fn revoke_route(
    State(ws): State<Ws>,
    me: Me,
    Path(tid): Path<String>,
) -> ApiResult<StatusCode> {
    revoke(&ws, &me.id, &tid).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------- command line ----------

const USAGE: &str = "usage: opencanvas-workspace admin ai-token create <email> --name <app> [--read-only] [--days <1-365>]
       opencanvas-workspace admin ai-token list <email>
       opencanvas-workspace admin ai-token revoke <email> <token id>";

/// `admin ai-token …`: the text to print.
pub async fn cli(ws: &Ws, args: &[String]) -> anyhow::Result<String> {
    let flag = |n: &str| {
        let i = args.iter().position(|a| a == n)?;
        args.get(i + 1).map(String::as_str)
    };
    let (Some(cmd), Some(email)) = (args.first(), args.get(1)) else {
        anyhow::bail!(USAGE);
    };
    let email = crate::auth::normalize_email(email)
        .ok_or_else(|| anyhow::anyhow!("not an e-mail address\n{USAGE}"))?;
    let user: Option<String> = sqlx::query_scalar(
        "SELECT id FROM users WHERE email = ? AND status = 'active' AND id NOT IN (SELECT user_id FROM agents)",
    )
    .bind(&email)
    .fetch_optional(&ws.db.pool)
    .await?;
    let user = user.ok_or_else(|| anyhow::anyhow!("no active account with that e-mail"))?;
    let say = |e: ApiError| anyhow::anyhow!("{}", e.message);
    Ok(match cmd.as_str() {
        "create" => {
            let name = flag("--name").ok_or_else(|| anyhow::anyhow!(USAGE))?;
            let days = match args.iter().any(|a| a == "--days") {
                true => Some(
                    flag("--days")
                        .and_then(|d| d.parse().ok())
                        .ok_or_else(|| anyhow::anyhow!("--days takes a number from 1 to 365"))?,
                ),
                false => None,
            };
            let read_only = args.iter().any(|a| a == "--read-only");
            let t = create(ws, &user, name, read_only, days)
                .await
                .map_err(say)?;
            let url = crate::agents::mcp_url(ws).await;
            format!(
                "Token {} for {email}, valid until {}. It is shown only now; keep it like a password.\n\n{}",
                t.id,
                crate::util::rfc3339(t.expires_at),
                serde_json::to_string_pretty(&config(&url, &t.token))?
            )
        }
        "list" => {
            let all = list(ws, &user).await.map_err(say)?;
            if all.is_empty() {
                return Ok("No tokens.".into());
            }
            let date = |v: &Value| v.as_i64().map(crate::util::rfc3339);
            all.iter()
                .map(|t| {
                    format!(
                        "{}  {}  {}  {} {}  last used: {}",
                        t["id"].as_str().unwrap_or("?"),
                        t["name"].as_str().unwrap_or("?"),
                        if t["readOnly"] == true {
                            "read only"
                        } else {
                            "read and write"
                        },
                        if t["expired"] == true {
                            "expired"
                        } else {
                            "until"
                        },
                        date(&t["expiresAt"]).unwrap_or_default(),
                        date(&t["lastUsedAt"]).as_deref().unwrap_or("never"),
                    )
                })
                .collect::<Vec<_>>()
                .join("\n")
        }
        "revoke" => {
            let tid = args.get(2).ok_or_else(|| anyhow::anyhow!(USAGE))?;
            revoke(ws, &user, tid)
                .await
                .map_err(|_| anyhow::anyhow!("no token with that id for {email}"))?;
            "Token removed. It stops working within a minute.".into()
        }
        _ => anyhow::bail!(USAGE),
    })
}
