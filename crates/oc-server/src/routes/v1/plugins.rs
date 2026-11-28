// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

//! Plugins: the host admin API `/api/v1/plugins…` (PLUG-06, host key) and the same operations
//! for the editor's marketplace and manager under `/v1/plugins…?ticket=` (PLUG-05), where the
//! launch token's `perms.plugins: "admin"` makes the person an admin. Every rule is enforced
//! in [`crate::plugins`]; these are thin adapters.
//!
//! Refusals carry the checks' codes: `PLUGIN_TAMPERED`, `PLUGIN_INVALID`, `PLUGIN_UNSIGNED`,
//! `PLUGIN_UNKNOWN_KEY`, `PLUGIN_BAD_SIGNATURE`, `PLUGIN_REVOKED`, `PLUGIN_NOT_IN_INDEX` and
//! `PLUGIN_INCOMPATIBLE` (422 at install, or 403 from the policy), `INDEX_EXPIRED` (503).

use axum::Json;
use axum::extract::{Path, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::Value;

use super::problem::Problem;
use super::{caller, links::host_key_only};
use crate::SharedState;
use crate::plugins::{Actor, PluginError};

type Answer = Result<Response, Problem>;

/// `?ticket=` (editor) and `?q=` (catalog search).
#[derive(Debug, Default, Deserialize)]
pub struct Q {
    pub ticket: Option<String>,
    pub q: Option<String>,
}

/// Every code the plugin operations answer (the OpenAPI catalogue lists each): from the store
/// and policy (`crate::plugins::code`) and from the package and index checks
/// (`oc_plugin::code`).
pub const CODES: &[&str] = &[
    "PLUGINS_OFF",
    "PLUGIN_ADMIN_REQUIRED",
    "PLUGIN_NOT_FOUND",
    "PLUGIN_CONSENT_REQUIRED",
    "PLUGIN_SOURCE_OFF",
    "PLUGIN_SERVER_OFF",
    "PLUGIN_CEILING",
    "PLUGIN_REGISTRY_UNAVAILABLE",
    "PLUGIN_NO_ROLLBACK",
    "PLUGIN_TAMPERED",
    "PLUGIN_INVALID",
    "PLUGIN_UNSIGNED",
    "PLUGIN_UNKNOWN_KEY",
    "PLUGIN_BAD_SIGNATURE",
    "PLUGIN_REVOKED",
    "PLUGIN_NOT_IN_INDEX",
    "PLUGIN_INCOMPATIBLE",
    "INDEX_EXPIRED",
];

impl From<PluginError> for Problem {
    fn from(e: PluginError) -> Self {
        let status = StatusCode::from_u16(e.status).unwrap_or(StatusCode::BAD_REQUEST);
        let mut p = Problem::new(status, e.code, e.message);
        if let Some((k, v)) = e.extra {
            p = p.with(k, v);
        }
        p
    }
}

/// The caller: an editor session (`ticket`) or the host with its key.
async fn actor(state: &SharedState, headers: &HeaderMap, q: &Q) -> Result<Actor, Problem> {
    if let Some(t) = q.ticket.as_deref() {
        let (host, grant) = crate::routes::session(state, t).await?;
        return Ok(Actor {
            host,
            admin: grant.perms.plugins_admin(),
            user_id: grant.user.id.clone(),
            user_name: grant.user.name.clone(),
        });
    }
    let p = caller(state, headers).await?;
    host_key_only(&p)?;
    Ok(Actor {
        user_name: p.host.name.clone(),
        host: p.host,
        admin: true,
        user_id: "host".into(),
    })
}

fn ok(v: Value) -> Answer {
    Ok(Json(v).into_response())
}

fn body(b: &[u8]) -> Result<Value, Problem> {
    if b.is_empty() {
        return Ok(Value::Object(Default::default()));
    }
    serde_json::from_slice(b).map_err(|e| Problem::bad_request("BAD_INPUT", format!("body: {e}")))
}

fn s<'a>(v: &'a Value, k: &str) -> Option<&'a str> {
    v.get(k).and_then(Value::as_str)
}

fn need<'a>(v: &'a Value, k: &str) -> Result<&'a str, Problem> {
    s(v, k).ok_or_else(|| Problem::bad_request("BAD_INPUT", format!("{k} is required")))
}

fn accept(v: &Value) -> Vec<String> {
    v.get("accept")
        .and_then(Value::as_array)
        .map(|a| {
            a.iter()
                .filter_map(|x| x.as_str().map(str::to_string))
                .collect()
        })
        .unwrap_or_default()
}

/// `GET …/plugins`: operator limits, policy, installed plugins, updates and the index state.
pub async fn overview(State(st): State<SharedState>, h: HeaderMap, Query(q): Query<Q>) -> Answer {
    let a = actor(&st, &h, &q).await?;
    ok(st.plugins.overview(&st.store, &a).await?)
}

/// `GET …/plugins/catalog?q=`: browse every registry.
pub async fn catalog(State(st): State<SharedState>, h: HeaderMap, Query(q): Query<Q>) -> Answer {
    let a = actor(&st, &h, &q).await?;
    ok(st
        .plugins
        .catalog(&st.store, &a, q.q.as_deref().unwrap_or(""))
        .await?)
}

/// `GET …/plugins/catalog/{registry}/{pluginId}`: details, versions, publisher, signatures.
pub async fn details(
    State(st): State<SharedState>,
    h: HeaderMap,
    Query(q): Query<Q>,
    Path((registry, id)): Path<(String, String)>,
) -> Answer {
    let a = actor(&st, &h, &q).await?;
    ok(st.plugins.details(&st.store, &a, &registry, &id).await?)
}

/// `POST …/plugins/install {registry, id, version?, accept, requestId?}`.
pub async fn install(
    State(st): State<SharedState>,
    h: HeaderMap,
    Query(q): Query<Q>,
    b: axum::body::Bytes,
) -> Answer {
    let a = actor(&st, &h, &q).await?;
    let v = body(&b)?;
    ok(st
        .plugins
        .install(
            &st.store,
            &a,
            need(&v, "registry")?,
            need(&v, "id")?,
            s(&v, "version"),
            &accept(&v),
            s(&v, "requestId"),
        )
        .await?)
}

/// `POST …/plugins/upload` (an `.ocplugin`, admins): checked and kept for an install.
pub async fn upload(
    State(st): State<SharedState>,
    h: HeaderMap,
    Query(q): Query<Q>,
    b: axum::body::Bytes,
) -> Answer {
    let a = actor(&st, &h, &q).await?;
    ok(st.plugins.upload(&st.store, &a, &b).await?)
}

/// `POST …/plugins/{pluginId}/update {version, accept}`: an update that waits for approval.
pub async fn update(
    State(st): State<SharedState>,
    h: HeaderMap,
    Query(q): Query<Q>,
    Path(id): Path<String>,
    b: axum::body::Bytes,
) -> Answer {
    let a = actor(&st, &h, &q).await?;
    let v = body(&b)?;
    let snap = st.plugins.snapshot();
    let reg = snap
        .install(&a.host.id, &id)
        .map(|i| i.registry.clone())
        .ok_or_else(|| Problem::not_found("PLUGIN_NOT_FOUND", "the plugin is not installed"))?;
    ok(st
        .plugins
        .install(
            &st.store,
            &a,
            &reg,
            &id,
            Some(need(&v, "version")?),
            &accept(&v),
            None,
        )
        .await?)
}

/// `POST …/plugins/{pluginId}/rollback`.
pub async fn rollback(
    State(st): State<SharedState>,
    h: HeaderMap,
    Query(q): Query<Q>,
    Path(id): Path<String>,
) -> Answer {
    let a = actor(&st, &h, &q).await?;
    ok(st.plugins.rollback(&st.store, &a, &id).await?)
}

/// `PATCH …/plugins/{pluginId} {enabled?, pinned?}`.
pub async fn patch(
    State(st): State<SharedState>,
    h: HeaderMap,
    Query(q): Query<Q>,
    Path(id): Path<String>,
    b: axum::body::Bytes,
) -> Answer {
    let a = actor(&st, &h, &q).await?;
    let v = body(&b)?;
    let flag = |k: &str| v.get(k).and_then(Value::as_bool);
    ok(st
        .plugins
        .patch(&st.store, &a, &id, flag("enabled"), flag("pinned"))
        .await?)
}

/// `DELETE …/plugins/{pluginId}`.
pub async fn remove(
    State(st): State<SharedState>,
    h: HeaderMap,
    Query(q): Query<Q>,
    Path(id): Path<String>,
) -> Answer {
    let a = actor(&st, &h, &q).await?;
    ok(st.plugins.remove(&st.store, &a, &id).await?)
}

/// `GET …/plugins/policy`.
pub async fn get_policy(State(st): State<SharedState>, h: HeaderMap, Query(q): Query<Q>) -> Answer {
    let a = actor(&st, &h, &q).await?;
    if !st.plugins.on_for(&a.host) {
        return Err(Problem::not_found(
            "PLUGINS_OFF",
            "plugins are not enabled on this server or for this host",
        ));
    }
    let p = st
        .plugins
        .policy(&st.store, &a.host.id)
        .await
        .map_err(|e| Problem::from(PluginError::from(e)))?;
    ok(serde_json::json!({"policy": p}))
}

/// `PUT …/plugins/policy` (admins).
pub async fn put_policy(
    State(st): State<SharedState>,
    h: HeaderMap,
    Query(q): Query<Q>,
    b: axum::body::Bytes,
) -> Answer {
    let a = actor(&st, &h, &q).await?;
    let v = body(&b)?;
    ok(st.plugins.put_policy(&st.store, &a, &v).await?)
}

/// `GET …/plugins/requests`: admins see all, people their own.
pub async fn requests(State(st): State<SharedState>, h: HeaderMap, Query(q): Query<Q>) -> Answer {
    let a = actor(&st, &h, &q).await?;
    ok(st.plugins.requests(&st.store, &a).await?)
}

/// `POST …/plugins/requests {registry, id, reason?}` (people).
pub async fn add_request(
    State(st): State<SharedState>,
    h: HeaderMap,
    Query(q): Query<Q>,
    b: axum::body::Bytes,
) -> Answer {
    let a = actor(&st, &h, &q).await?;
    let v = body(&b)?;
    ok(st
        .plugins
        .request(
            &st.store,
            &a,
            need(&v, "registry")?,
            need(&v, "id")?,
            s(&v, "reason").unwrap_or(""),
        )
        .await?)
}

/// `POST …/plugins/requests/{requestId}/decline {reason?}` (admins).
pub async fn decline(
    State(st): State<SharedState>,
    h: HeaderMap,
    Query(q): Query<Q>,
    Path(rid): Path<String>,
    b: axum::body::Bytes,
) -> Answer {
    let a = actor(&st, &h, &q).await?;
    let v = body(&b)?;
    ok(st
        .plugins
        .close_request(
            &st.store,
            &a,
            &rid,
            "declined",
            s(&v, "reason").unwrap_or(""),
        )
        .await?)
}

/// `POST …/plugins/requests/{requestId}/close` (admins): already installed, or done.
pub async fn close(
    State(st): State<SharedState>,
    h: HeaderMap,
    Query(q): Query<Q>,
    Path(rid): Path<String>,
) -> Answer {
    let a = actor(&st, &h, &q).await?;
    ok(st
        .plugins
        .close_request(&st.store, &a, &rid, "closed", "")
        .await?)
}

/// `POST …/plugins/refresh` (admins): "Check now".
pub async fn refresh(State(st): State<SharedState>, h: HeaderMap, Query(q): Query<Q>) -> Answer {
    let a = actor(&st, &h, &q).await?;
    if !st.plugins.on_for(&a.host) {
        return Err(Problem::not_found(
            "PLUGINS_OFF",
            "plugins are not enabled on this server or for this host",
        ));
    }
    if !a.admin {
        return Err(Problem::new(
            StatusCode::FORBIDDEN,
            "PLUGIN_ADMIN_REQUIRED",
            "only plugin admins can check for updates",
        ));
    }
    st.plugins
        .refresh(&st.store)
        .await
        .map_err(|e| Problem::from(PluginError::from(e)))?;
    ok(st.plugins.overview(&st.store, &a).await?)
}

#[cfg(test)]
mod tests {
    #[test]
    fn every_store_and_check_code_is_listed() {
        use crate::plugins::code as s;
        use oc_plugin::code as c;
        for k in [
            s::OFF,
            s::ADMIN_REQUIRED,
            s::NOT_FOUND,
            s::CONSENT_REQUIRED,
            s::SOURCE_OFF,
            s::SERVER_OFF,
            s::CEILING,
            s::UNAVAILABLE,
            s::NO_ROLLBACK,
            c::INVALID,
            c::TAMPERED,
            c::UNSIGNED,
            c::UNKNOWN_KEY,
            c::BAD_SIGNATURE,
            c::REVOKED,
            c::NOT_IN_INDEX,
            c::INCOMPATIBLE,
            c::INDEX_EXPIRED,
        ] {
            assert!(super::CODES.contains(&k), "{k}");
        }
    }
}
