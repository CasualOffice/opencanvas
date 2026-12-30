#![allow(dead_code)]
// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

//! Test harness: an in-process mock host, a temp SQLite store and simulated y-websocket peers.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::body::Bytes;
use axum::extract::{Path, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::IntoResponse;
use axum::routing::get;
use oc_server::config::{Config, RoomConfig};
use oc_server::grant::{FileRef, Grant, Perms, Role, User, room_id};
use oc_server::host_client::signature;
use oc_server::hosts::{HostConfig, Hosts};
use oc_server::room::{Membership, Outbound, protocol};
use oc_server::{AppState, SharedState};
use serde_json::{Value, json};
use tokio::sync::mpsc;
use yrs::encoding::read::Cursor;
use yrs::sync::protocol::MessageReader;
use yrs::sync::{Message, SyncMessage};
use yrs::updates::decoder::{Decode, DecoderV1};
use yrs::{Doc, ReadTxn, StateVector, Transact, Update};

pub const SECRET: &str = "dev-secret-change-me";
pub const FILE: &str = "doc_1";

#[derive(Clone, Debug)]
pub struct RecordedPut {
    pub headers: HeaderMap,
    pub body: Vec<u8>,
    pub signature_ok: bool,
}

#[derive(Default)]
pub struct HostState {
    pub files: HashMap<String, (Vec<u8>, u64)>,
    pub puts: Vec<RecordedPut>,
    pub gets: usize,
    pub conflict: bool,
    /// PUTs answer 500 while set (host outage).
    pub fail: bool,
    /// `GET /files/{id}` waits this long before answering (a slow host, RLB-01c).
    pub get_delay_ms: u64,
    /// Bodies POSTed to `/files/{id}/copies` (conflict policy `copy`).
    pub copies: Vec<RecordedPut>,
    /// Uploads: content type and body.
    pub uploads: Vec<(String, Vec<u8>)>,
    /// Requests to `/assets/{id}` (with whether the signature verified).
    pub asset_gets: Vec<(String, bool)>,
    /// `/assets/redirect` answers 302 to this URL.
    pub redirect_to: Option<String>,
    /// `POST /mentions` calls (body, headers, v2 signature ok).
    pub mentions: Vec<RecordedPut>,
    /// The next this-many `POST /mentions` calls answer 503.
    pub mentions_fail: u32,
    /// `GET /files/{id}/members` answer (docs/21 revision 2); `None` = 404.
    pub members: Option<Value>,
    /// (file id, query, signature ok) of every members call.
    pub members_calls: Vec<(String, String, bool)>,
    /// Bearer tokens the host refuses on `PUT /files/{id}` with 403 (a revoked grant).
    pub denied_tokens: std::collections::HashSet<String>,
    /// `POST /access` answers: user id -> role word (docs/05). `None` = 404 (not implemented).
    pub access: Option<HashMap<String, String>>,
    /// (fileId, userId, v2 signature ok) of every access call.
    pub access_calls: Vec<(String, String, bool)>,
    /// LIVE-01: per-file `/access` answers, (fileId, userId) -> role word; checked before
    /// `access`. A file listed here for nobody answers `none`.
    pub access_files: HashMap<(String, String), String>,
    /// LIVE-03: the `path` a per-file `/access` answer carries (fileId -> path), sent whatever
    /// the role (the server must drop it for a person without access).
    pub access_paths: HashMap<String, String>,
    /// docs/45 §5A.4: (fileId, userId) pairs whose `/access` answer says `owner: true`.
    pub access_owner: std::collections::HashSet<(String, String)>,
    /// What `POST /agents/token` answers for the key `oca_good`.
    pub agent_token: Option<String>,
    pub agent_token_calls: usize,
    /// LIVE-01: `POST /files` answers on (the default); off = 404 (not implemented).
    pub create_off: bool,
    /// LIVE-01: `POST /files` calls (body, headers, v2 signature ok).
    pub creates: Vec<RecordedPut>,
    /// `GET /files/{id}/versions` answer (docs/30 §3.1); `None` = 404 (not implemented).
    pub versions: Option<Value>,
    /// `GET /files/{id}/versions/{v}` bodies by version id (absent = 404).
    pub version_bodies: HashMap<String, Vec<u8>>,
    /// (path and query, v2 signature ok, bearer) of every version call.
    pub version_calls: Vec<(String, bool, String)>,
    /// `POST /api/hooks` webhook deliveries (WH-01); `signature_ok` checks v2 with [`SECRET`].
    pub hooks: Vec<RecordedPut>,
    /// The next answers of `POST /api/hooks` (status, extra headers); empty = 204.
    pub hook_answers: std::collections::VecDeque<(u16, Vec<(&'static str, String)>)>,
    /// Requests that reached `/api/elsewhere` (a redirect target that must never be followed).
    pub elsewhere: usize,
    /// `GET /search` answer (SRCH-03); `None` = 404 (not implemented).
    pub search: Option<Value>,
    /// (path and query, v2 signature ok, bearer) of every search call.
    pub search_calls: Vec<(String, bool, String)>,
    /// `GET /search` waits this long before answering.
    pub search_delay_ms: u64,
    /// LINK-03: `POST /access/batch` answers 404 (not implemented) while set.
    pub access_batch_off: bool,
    /// LINK-03: `POST /access/batch` answers 500 while set (a failing host).
    pub access_batch_fail: bool,
    /// LINK-03: (userId, fileIds, v2 signature ok) of every batch call.
    pub access_batch_calls: Vec<(String, Vec<String>, bool)>,
    /// LINK-A4 / GRAPH-A2: `/access` and `/access/batch` wait this long (a host at 20 ms).
    pub access_delay_ms: u64,
}

pub const PNG_1X1: [u8; 70] = [
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x44, 0x41, 0x54, 0x78, 0xda, 0x63, 0xfc, 0xcf, 0xc0, 0xf0,
    0x1f, 0x00, 0x05, 0x05, 0x02, 0x00, 0x5f, 0xc8, 0xf1, 0xd2, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45,
    0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
];

/// Keeps an upload: `(content type, body)` in `uploads`.
async fn post_asset(
    State(s): State<Shared>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> axum::response::Response {
    if !verify(&headers, &body) {
        return StatusCode::UNAUTHORIZED.into_response();
    }
    let ctype = headers["content-type"].to_str().unwrap().to_string();
    s.lock().unwrap().uploads.push((ctype, body.to_vec()));
    let url = format!("https://files.example/{id}/a_1.png");
    (
        StatusCode::CREATED,
        axum::Json(json!({"assetId": "a_1", "url": url})),
    )
        .into_response()
}

async fn asset(
    State(s): State<Shared>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> axum::response::Response {
    let mut st = s.lock().unwrap();
    st.asset_gets.push((id.clone(), verify(&headers, b"")));
    if id == "redirect"
        && let Some(to) = st.redirect_to.clone()
    {
        return (StatusCode::FOUND, [("location", to)]).into_response();
    }
    match id.as_str() {
        // Over the 10 MB cap (a valid PNG header, then padding).
        "big" => {
            let mut b = PNG_1X1.to_vec();
            b.resize(10 * 1024 * 1024 + 1, 0);
            return ([("content-type", "image/png")], b).into_response();
        }
        // A document for the preview route (not an image).
        "doc.pdf" => {
            return (
                [("content-type", "application/pdf")],
                b"%PDF-1.4\n%%EOF\n".to_vec(),
            )
                .into_response();
        }
        // Over the 50 MB preview cap.
        "huge.pdf" => {
            return (
                [("content-type", "application/pdf")],
                vec![0u8; 50 * 1024 * 1024 + 1],
            )
                .into_response();
        }
        // Image bytes, but not served as an image.
        "text" => return ([("content-type", "text/html")], PNG_1X1.to_vec()).into_response(),
        _ => {}
    }
    ([("content-type", "image/png")], PNG_1X1.to_vec()).into_response()
}

pub type Shared = Arc<Mutex<HostState>>;

fn verify(headers: &HeaderMap, body: &[u8]) -> bool {
    let Some(sig) = headers
        .get("x-opencanvas-signature")
        .and_then(|v| v.to_str().ok())
    else {
        return false;
    };
    let Some(t) = sig
        .strip_prefix("t=")
        .and_then(|s| s.split(',').next())
        .and_then(|t| t.parse::<i64>().ok())
    else {
        return false;
    };
    // v1 first (what older hosts check), then v2 (method + path bound, SEC-18).
    sig.starts_with(&format!("{},v2=", signature(SECRET.as_bytes(), t, body)))
}

async fn get_file(
    State(s): State<Shared>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> impl IntoResponse {
    let delay = s.lock().unwrap().get_delay_ms;
    if delay > 0 {
        tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
    }
    let mut st = s.lock().unwrap();
    st.gets += 1;
    if !verify(&headers, b"") {
        return (StatusCode::UNAUTHORIZED, HeaderMap::new(), Vec::new());
    }
    match st.files.get(&id) {
        Some((bytes, v)) => {
            let mut h = HeaderMap::new();
            h.insert("etag", format!("\"{v}\"").parse().unwrap());
            h.insert(
                "content-type",
                "application/vnd.opencanvas+zip".parse().unwrap(),
            );
            (StatusCode::OK, h, bytes.clone())
        }
        None => (StatusCode::NOT_FOUND, HeaderMap::new(), Vec::new()),
    }
}

async fn put_file(
    State(s): State<Shared>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> impl IntoResponse {
    let mut st = s.lock().unwrap();
    let signature_ok = verify(&headers, &body);
    st.puts.push(RecordedPut {
        headers: headers.clone(),
        body: body.to_vec(),
        signature_ok,
    });
    let current = st.files.get(&id).map_or(0, |f| f.1);
    let if_match = headers
        .get("if-match")
        .and_then(|v| v.to_str().ok())
        .map(|v| v.trim_matches('"').to_string());
    if st.denied_tokens.contains(&bearer(&headers)) {
        return (
            StatusCode::FORBIDDEN,
            axum::Json(json!({"error": "forbidden"})),
        );
    }
    if st.fail {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            axum::Json(json!({"error": "down"})),
        );
    }
    if st.conflict || if_match.is_some_and(|m| m != current.to_string()) {
        return (
            StatusCode::CONFLICT,
            axum::Json(json!({"version": current.to_string()})),
        );
    }
    st.files.insert(id, (body.to_vec(), current + 1));
    (
        StatusCode::OK,
        axum::Json(json!({"version": (current + 1).to_string()})),
    )
}

async fn post_copy(
    State(s): State<Shared>,
    Path(id): Path<String>,
    headers: HeaderMap,
    body: Bytes,
) -> impl IntoResponse {
    let mut st = s.lock().unwrap();
    let signature_ok = verify(&headers, &body);
    st.copies.push(RecordedPut {
        headers,
        body: body.to_vec(),
        signature_ok,
    });
    let new_id = format!("{id}_copy{}", st.copies.len());
    st.files.insert(new_id.clone(), (body.to_vec(), 1));
    (
        StatusCode::CREATED,
        axum::Json(json!({"fileId": new_id, "url": format!("http://host/files/{new_id}")})),
    )
}

/// v2 signature check (method + path bound) for `POST /api/mentions`.
fn verify_v2(headers: &HeaderMap, path: &str, body: &[u8]) -> bool {
    let Some(sig) = headers
        .get("x-opencanvas-signature")
        .and_then(|v| v.to_str().ok())
    else {
        return false;
    };
    let Some(t) = sig
        .strip_prefix("t=")
        .and_then(|s| s.split(',').next())
        .and_then(|t| t.parse::<i64>().ok())
    else {
        return false;
    };
    sig == oc_server::host_client::signature_header(SECRET.as_bytes(), t, "POST", path, body)
}

async fn mentions(State(s): State<Shared>, headers: HeaderMap, body: Bytes) -> impl IntoResponse {
    let mut st = s.lock().unwrap();
    let signature_ok = verify_v2(&headers, "/api/mentions", &body);
    st.mentions.push(RecordedPut {
        headers,
        body: body.to_vec(),
        signature_ok,
    });
    if st.mentions_fail > 0 {
        st.mentions_fail -= 1;
        return StatusCode::SERVICE_UNAVAILABLE;
    }
    StatusCode::NO_CONTENT
}

async fn hooks(
    State(s): State<Shared>,
    headers: HeaderMap,
    body: Bytes,
) -> axum::response::Response {
    let mut st = s.lock().unwrap();
    let signature_ok = verify_v2(&headers, "/api/hooks", &body);
    st.hooks.push(RecordedPut {
        headers,
        body: body.to_vec(),
        signature_ok,
    });
    let (status, extra) = st.hook_answers.pop_front().unwrap_or((204, vec![]));
    let mut res = StatusCode::from_u16(status).unwrap().into_response();
    for (k, v) in extra {
        res.headers_mut().insert(k, v.parse().unwrap());
    }
    res
}

async fn elsewhere(State(s): State<Shared>) -> StatusCode {
    s.lock().unwrap().elsewhere += 1;
    StatusCode::NO_CONTENT
}

fn bearer(headers: &HeaderMap) -> String {
    headers
        .get("authorization")
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or_default()
        .to_string()
}

#[derive(serde::Deserialize)]
struct MembersQuery {
    #[serde(default)]
    q: String,
}

async fn members(
    State(s): State<Shared>,
    Path(id): Path<String>,
    axum::extract::Query(mq): axum::extract::Query<MembersQuery>,
    headers: HeaderMap,
) -> impl IntoResponse {
    let ok = verify(&headers, b"") && !bearer(&headers).is_empty();
    let mut st = s.lock().unwrap();
    st.members_calls.push((id, mq.q, ok));
    if !ok {
        return (StatusCode::UNAUTHORIZED, axum::Json(json!([])));
    }
    match &st.members {
        None => (StatusCode::NOT_FOUND, axum::Json(json!({"error": "no"}))),
        Some(v) => (StatusCode::OK, axum::Json(v.clone())),
    }
}

async fn access(State(s): State<Shared>, headers: HeaderMap, body: Bytes) -> impl IntoResponse {
    let delay = s.lock().unwrap().access_delay_ms;
    if delay > 0 {
        tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
    }
    let ok = verify_v2(&headers, "/api/access", &body);
    let v: Value = serde_json::from_slice(&body).unwrap_or_default();
    let (file, user) = (
        v["fileId"].as_str().unwrap_or_default().to_string(),
        v["userId"].as_str().unwrap_or_default().to_string(),
    );
    let mut st = s.lock().unwrap();
    st.access_calls.push((file.clone(), user.clone(), ok));
    if let Some(role) = st.access_files.get(&(file.clone(), user.clone())) {
        // LIVE-03 (5e): "gone" stands for a deleted file, answered 410.
        if role == "gone" {
            return (StatusCode::GONE, axum::Json(json!({})));
        }
        let mut answer = json!({"role": role, "name": format!("Name of {file}")});
        if let Some(path) = st.access_paths.get(&file) {
            answer["path"] = json!(path);
        }
        if st.access_owner.contains(&(file.clone(), user.clone())) {
            answer["owner"] = json!(true);
        }
        return (StatusCode::OK, axum::Json(answer));
    }
    if st.access_files.keys().any(|(f, _)| *f == file) {
        return (StatusCode::OK, axum::Json(json!({"role": "none"})));
    }
    match &st.access {
        None => (StatusCode::NOT_FOUND, axum::Json(json!({"error": "no"}))),
        Some(m) => {
            let role = m.get(&user).cloned().unwrap_or_else(|| "none".into());
            (StatusCode::OK, axum::Json(json!({"role": role})))
        }
    }
}

/// One file's `/access` answer as [`access`] gives it: `None` = 404, `Some(None)` = 410.
fn access_answer(st: &HostState, file: &str, user: &str) -> Option<Option<Value>> {
    if let Some(role) = st.access_files.get(&(file.to_string(), user.to_string())) {
        if role == "gone" {
            return Some(None);
        }
        let mut answer = json!({"role": role, "name": format!("Name of {file}")});
        if let Some(path) = st.access_paths.get(file) {
            answer["path"] = json!(path);
        }
        return Some(Some(answer));
    }
    if st.access_files.keys().any(|(f, _)| f == file) {
        return Some(Some(json!({"role": "none"})));
    }
    let m = st.access.as_ref()?;
    let role = m.get(user).cloned().unwrap_or_else(|| "none".into());
    Some(Some(json!({"role": role})))
}

/// `POST /access/batch` (LINK-03): the per-file answers in one list; deleted files as
/// `{gone: true}`; files the host refuses as `role: "none"` (or left out).
async fn access_batch(
    State(s): State<Shared>,
    headers: HeaderMap,
    body: Bytes,
) -> impl IntoResponse {
    let delay = s.lock().unwrap().access_delay_ms;
    if delay > 0 {
        tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
    }
    let ok = verify_v2(&headers, "/api/access/batch", &body);
    let v: Value = serde_json::from_slice(&body).unwrap_or_default();
    let user = v["userId"].as_str().unwrap_or_default().to_string();
    let files: Vec<String> = v["fileIds"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|f| f.as_str().map(String::from))
        .collect();
    let mut st = s.lock().unwrap();
    st.access_batch_calls
        .push((user.clone(), files.clone(), ok));
    if st.access_batch_off {
        return (StatusCode::NOT_FOUND, axum::Json(json!({})));
    }
    if st.access_batch_fail {
        return (StatusCode::INTERNAL_SERVER_ERROR, axum::Json(json!({})));
    }
    let mut items = vec![];
    for f in files {
        match access_answer(&st, &f, &user) {
            None => {}
            Some(None) => items.push(json!({"fileId": f, "gone": true})),
            Some(Some(mut a)) => {
                a["fileId"] = json!(f);
                items.push(a);
            }
        }
    }
    (StatusCode::OK, axum::Json(json!({"items": items})))
}

/// `POST /files` (LIVE-01): creates `live_<n>` (empty: the first load is a new canvas) and
/// gives the caller edit on it, as a host would by default (the parent's ACL).
async fn create_file(
    State(s): State<Shared>,
    headers: HeaderMap,
    body: Bytes,
) -> impl IntoResponse {
    let ok = verify_v2(&headers, "/api/files", &body);
    let mut st = s.lock().unwrap();
    st.creates.push(RecordedPut {
        headers: headers.clone(),
        body: body.to_vec(),
        signature_ok: ok,
    });
    if st.create_off {
        return (StatusCode::NOT_FOUND, axum::Json(json!({})));
    }
    let id = format!("live_{}", st.creates.len());
    // Over MCP there is no bearer: the signed body names the person (docs/45 §4.2).
    let v: Value = serde_json::from_slice(&body).unwrap_or_default();
    let user = bearer(&headers)
        .strip_prefix("cb-")
        .or(v["userId"].as_str())
        .unwrap_or_default()
        .to_string();
    st.access_owner.insert((id.clone(), user.clone()));
    st.access_files
        .insert((id.clone(), user), "edit".to_string());
    if let Some(u) = v["shareWith"].as_str() {
        st.access_files
            .insert((id.clone(), u.to_string()), "edit".to_string());
    }
    let url = format!("https://host.example/c/{id}");
    (
        StatusCode::CREATED,
        axum::Json(json!({"fileId": id, "url": url})),
    )
}

/// `POST /agents/token` (docs/45 §5A.5): the key `oca_good` is the agent `a_bot`.
async fn agent_token(
    State(s): State<Shared>,
    headers: HeaderMap,
    body: Bytes,
) -> impl IntoResponse {
    let ok = verify_v2(&headers, "/api/agents/token", &body);
    let v: Value = serde_json::from_slice(&body).unwrap_or_default();
    let mut st = s.lock().unwrap();
    st.agent_token_calls += 1;
    match st.agent_token.clone() {
        Some(t) if ok && v["key"] == "oca_good" => {
            (StatusCode::OK, axum::Json(json!({"token": t})))
        }
        _ => (StatusCode::UNAUTHORIZED, axum::Json(json!({}))),
    }
}

async fn list_versions(
    State(s): State<Shared>,
    Path(id): Path<String>,
    uri: axum::http::Uri,
    headers: HeaderMap,
) -> impl IntoResponse {
    let mut st = s.lock().unwrap();
    let pq = uri
        .path_and_query()
        .map(|p| p.to_string())
        .unwrap_or_default();
    let ok = verify_v2_pq(&headers, "GET", &pq, b"");
    st.version_calls.push((pq, ok, bearer(&headers)));
    let _ = id;
    match &st.versions {
        Some(v) => (StatusCode::OK, axum::Json(v.clone())),
        None => (StatusCode::NOT_FOUND, axum::Json(json!({}))),
    }
}

async fn get_version(
    State(s): State<Shared>,
    Path((_id, v)): Path<(String, String)>,
    uri: axum::http::Uri,
    headers: HeaderMap,
) -> impl IntoResponse {
    let mut st = s.lock().unwrap();
    let pq = uri
        .path_and_query()
        .map(|p| p.to_string())
        .unwrap_or_default();
    let ok = verify_v2_pq(&headers, "GET", &pq, b"");
    st.version_calls.push((pq, ok, bearer(&headers)));
    match st.version_bodies.get(&v) {
        Some(b) => (StatusCode::OK, b.clone()),
        None => (StatusCode::GONE, Vec::new()),
    }
}

async fn search(
    State(s): State<Shared>,
    uri: axum::http::Uri,
    headers: HeaderMap,
) -> axum::response::Response {
    let (answer, delay) = {
        let mut st = s.lock().unwrap();
        let pq = uri
            .path_and_query()
            .map(|p| p.to_string())
            .unwrap_or_default();
        let ok = verify_v2_pq(&headers, "GET", &pq, b"");
        st.search_calls.push((pq, ok, bearer(&headers)));
        (st.search.clone(), st.search_delay_ms)
    };
    if delay > 0 {
        tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
    }
    match answer {
        Some(v) => axum::Json(v).into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// v2 signature check for any method and path with query.
fn verify_v2_pq(headers: &HeaderMap, method: &str, pq: &str, body: &[u8]) -> bool {
    let Some(sig) = headers
        .get("x-opencanvas-signature")
        .and_then(|v| v.to_str().ok())
    else {
        return false;
    };
    let t: i64 = sig
        .split(',')
        .find_map(|p| p.strip_prefix("t="))
        .and_then(|t| t.parse().ok())
        .unwrap_or(0);
    let want = oc_server::host_client::signature_header(SECRET.as_bytes(), t, method, pq, body);
    want == sig
}

/// Starts the mock host; returns its callback base URL and shared state.
pub async fn mock_host() -> (String, Shared) {
    let state: Shared = Arc::default();
    let app = Router::new()
        .route("/api/files/{id}", get(get_file).put(put_file))
        .route("/api/files/{id}/copies", axum::routing::post(post_copy))
        .route("/api/files/{id}/assets", axum::routing::post(post_asset))
        .route("/api/files/{id}/members", get(members))
        .route("/api/files/{id}/versions", get(list_versions))
        .route("/api/files/{id}/versions/{v}", get(get_version))
        .route("/api/mentions", axum::routing::post(mentions))
        .route("/api/hooks", axum::routing::post(hooks))
        .route("/api/elsewhere", axum::routing::any(elsewhere))
        .route("/api/access", axum::routing::post(access))
        .route("/api/access/batch", axum::routing::post(access_batch))
        .route("/api/files", axum::routing::post(create_file))
        .route("/api/agents/token", axum::routing::post(agent_token))
        .route("/api/search", get(search))
        .route("/assets/{id}", get(asset))
        .with_state(state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}/api"), state)
}

pub fn host_config(base: &str) -> HostConfig {
    HostConfig {
        id: "sample".into(),
        name: "Sample".into(),
        mode: "jwt".into(),
        jwt_alg: "HS256".into(),
        jwt_secret: Some(SECRET.into()),
        jwt_public_key: None,
        jwt_jwks_url: None,
        callback_secret: None,
        api_key: None,
        callback_base: base.into(),
        wopi_allowlist: vec![],
        allowed_origins: vec!["http://localhost:4000".into()],
        frame_ancestors: vec![],
        asset_origins: vec![],
        original_callback_base: None,
        storage: "host".into(),
        template: None,
        template_bytes: None,
        // Partial sync is on by default from 0.4; these suites test whole rooms and opt in
        // where they test parts (tests/partial_sync.rs).
        flags: toml::toml! { partial_sync = false },
        versions: Default::default(),
        ai: Default::default(),
        api: Default::default(),
        webhooks: Default::default(),
        blocks: Default::default(),
        editor: Default::default(),
        live: Default::default(),
        search: Default::default(),
        links: Default::default(),
        automation: Default::default(),
        offline: Default::default(),
    }
}

pub fn room_cfg() -> RoomConfig {
    RoomConfig {
        autosave_debounce: Duration::from_secs(3600),
        autosave_max: Duration::from_secs(3600),
        tick: Duration::from_millis(20),
        // Most tests check the strict WAL path; memory durability has its own (durability.rs).
        durability: oc_server::config::Durability::Wal,
        ..RoomConfig::default()
    }
}

pub fn temp_db() -> std::path::PathBuf {
    std::env::temp_dir().join(format!("oc-test-{}.db", ulid::Ulid::new()))
}

/// A fixed test key-encryption key, so a second `AppState` on the same DB can read the first's rows.
pub const TEST_KEK: &str = "MDEyMzQ1Njc4OWFiY2RlZjAxMjM0NTY3ODlhYmNkZWY=";

pub async fn app(base: &str, rooms: RoomConfig) -> SharedState {
    app_custom(base, rooms, &temp_db(), |_| {}).await
}

/// Like `app` with an explicit DB file and a hook to adjust the host entry.
pub async fn app_custom(
    base: &str,
    rooms: RoomConfig,
    db: &std::path::Path,
    tweak: impl FnOnce(&mut HostConfig),
) -> SharedState {
    app_full(base, rooms, db, tweak, |_| {}).await
}

/// Like `app_custom`, with a hook for the server config too.
pub async fn app_full(
    base: &str,
    rooms: RoomConfig,
    db: &std::path::Path,
    tweak: impl FnOnce(&mut HostConfig),
    tweak_cfg: impl FnOnce(&mut Config),
) -> SharedState {
    let mut host = host_config(base);
    tweak(&mut host);
    let mut cfg = Config {
        bind: "127.0.0.1:0".into(),
        public_url: None,
        database_url: format!("sqlite://{}?mode=rwc", db.display()),
        hosts_file: "unused".into(),
        web_dir: "unused".into(),
        callback_base_override: None,
        pdf_renderer: None,
        metrics_token: None,
        wal_redis_url: None,
        storage_redis_url: None,
        kek: Some(oc_server::crypto::Kek::from_b64(TEST_KEK).unwrap()),
        rooms,
        ai: None,
        import_off: false,
        plugins: None,
        unfurl: Default::default(),
        wopi_proof: Some(test_proof_keys()),
        blocks: Default::default(),
    };
    tweak_cfg(&mut cfg);
    AppState::new(cfg, Hosts::from_list(vec![host]))
        .await
        .unwrap()
}

/// The WOPI proof keys of every test server (current `keys/rsa.pem`, old
/// `keys/wopi-proof-old.pem`).
pub fn test_proof_keys() -> oc_server::proof::ProofKeys {
    oc_server::proof::ProofKeys::from_pem(
        include_str!("../keys/rsa.pem"),
        Some(include_str!("../keys/wopi-proof-old.pem")),
    )
    .unwrap()
}

/// Turns the server-wide AI switch on (as `OC_AI_CONFIG` with `[ai] enabled = true` would).
pub fn ai_server_on(c: &mut Config) {
    c.ai = Some(oc_server::ai::config::AiConfig {
        enabled: true,
        ..Default::default()
    });
}

/// Like `app_custom`, with the server-wide AI switch on.
pub async fn app_ai(
    base: &str,
    rooms: RoomConfig,
    db: &std::path::Path,
    tweak: impl FnOnce(&mut HostConfig),
) -> SharedState {
    app_full(base, rooms, db, tweak, ai_server_on).await
}

pub fn grant(user: &str, role: Role) -> Grant {
    Grant {
        ext_blocks: false,
        links_caps: false,
        subdoc: false,
        live: Default::default(),
        wopi_history: None,
        host_id: "sample".into(),
        room: room_id("sample", FILE),
        role,
        user: User {
            id: user.into(),
            name: format!("Name of {user}"),
            color: "#123456".into(),
            ..Default::default()
        },
        file: FileRef {
            id: FILE.into(),
            name: "Doc one".into(),
            version: Some("0".into()),
            app: None,
        },
        perms: Perms {
            history: None,
            restore: true,
            commit_message: true,
            export: true,
            download: true,
            comment: true,
            print: true,
            live: false,
            offline: false,
            automate: false,
            offline_reason: None,
            plugins: None,
        },
        callback_token: format!("cb-{user}"),
        members: vec![],
    }
}

/// A y-websocket-like peer talking to a room through channels.
pub struct Peer {
    pub doc: Doc,
    pub membership: Option<Membership>,
    rx: mpsc::UnboundedReceiver<Outbound>,
    pub controls: Vec<Value>,
    pub denied: usize,
    pub awareness: Vec<yrs::sync::AwarenessUpdate>,
    /// PSYNC-02: subdocument frames (type 101) as received: `(guid, inner message)`.
    pub subs: Vec<(String, Message)>,
    /// Close code the server sent, if any.
    pub closed: Option<u16>,
}

impl Peer {
    pub async fn join(state: &SharedState, g: Grant) -> Peer {
        let host = state.hosts.get("sample").unwrap();
        let (tx, rx) = mpsc::unbounded_channel();
        let membership = state.rooms.join(&host, Arc::new(g), tx).await.unwrap();
        let doc = Doc::new();
        let peer = Peer {
            doc,
            membership: Some(membership),
            rx,
            controls: vec![],
            denied: 0,
            awareness: vec![],
            closed: None,
            subs: vec![],
        };
        let sv = peer.doc.transact().state_vector();
        peer.send(protocol::step1(sv));
        peer
    }

    pub fn send(&self, frame: Vec<u8>) {
        self.membership.as_ref().unwrap().try_send(frame);
    }

    fn on_frame(&mut self, data: &[u8]) {
        let mut d = DecoderV1::new(Cursor::new(data));
        let msgs: Vec<Message> = MessageReader::new(&mut d)
            .collect::<Result<_, _>>()
            .unwrap();
        for m in msgs {
            match m {
                Message::Sync(SyncMessage::SyncStep1(sv)) => {
                    let diff = self.doc.transact().encode_state_as_update_v1(&sv);
                    self.send(protocol::step2(diff));
                }
                Message::Sync(SyncMessage::SyncStep2(u) | SyncMessage::Update(u)) => {
                    self.doc
                        .transact_mut()
                        .apply_update(Update::decode_v1(&u).unwrap())
                        .unwrap();
                }
                Message::Custom(100, body) => {
                    self.controls.push(serde_json::from_slice(&body).unwrap())
                }
                Message::Custom(101, body) => {
                    use yrs::encoding::read::Read;
                    let mut d = DecoderV1::new(Cursor::new(&body));
                    let guid = d.read_string().unwrap().to_string();
                    self.subs.push((guid, Message::decode(&mut d).unwrap()));
                }
                Message::Auth(Some(_)) => self.denied += 1,
                Message::Awareness(a) => self.awareness.push(a),
                _ => {}
            }
        }
    }

    /// Processes everything that arrives until the line is quiet for 150 ms.
    pub async fn settle(&mut self) {
        while let Ok(Some(out)) =
            tokio::time::timeout(Duration::from_millis(150), self.rx.recv()).await
        {
            match out {
                Outbound::Frame(f) => self.on_frame(&f),
                Outbound::Close(code, _) => self.closed = Some(code),
            }
        }
    }

    /// Runs `f` against the local doc and ships the resulting update.
    pub fn edit(&self, f: impl FnOnce(&Doc)) {
        let sv = self.doc.transact().state_vector();
        f(&self.doc);
        let update = self.doc.transact().encode_state_as_update_v1(&sv);
        self.send(protocol::update(update));
    }

    pub fn leave(&mut self) {
        self.membership.take();
    }
}

pub fn json_of(doc: &Doc) -> Value {
    let d = oc_model::new_doc();
    let state = doc
        .transact()
        .encode_state_as_update_v1(&StateVector::default());
    oc_model::ocanvas::apply_update_bytes(&d, &state).unwrap();
    oc_model::doc_to_json(&d)
}

pub async fn server_json(state: &SharedState) -> Value {
    let host = state.hosts.get("sample").unwrap();
    let bytes = state
        .rooms
        .state(&host, &grant("u_x", Role::View))
        .await
        .unwrap();
    let d = oc_model::new_doc();
    oc_model::ocanvas::apply_update_bytes(&d, &bytes).unwrap();
    oc_model::doc_to_json(&d)
}

/// Serves the router for `state` on a random port; returns `127.0.0.1:<port>`.
pub async fn serve_state(state: SharedState) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        axum::serve(listener, oc_server::router(state))
            .await
            .unwrap()
    });
    format!("127.0.0.1:{}", addr.port())
}

pub fn ocanvas_text(bytes: &[u8]) -> String {
    let doc = oc_model::read_ocanvas(bytes).unwrap().doc;
    let v = oc_model::doc_to_json(&doc);
    v["content"]
        .as_array()
        .map(|a| a.iter().filter_map(|n| n["text"].as_str()).collect())
        .unwrap_or_default()
}

pub async fn wait_until(mut f: impl FnMut() -> bool) {
    for _ in 0..200 {
        if f() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    panic!("condition not met in time");
}

/// docs/15 §2 (PSYNC-BUG-2): whether the canvas of a session answer `s` is new, as the editor
/// learns it: the session's `isNew` when the room opened within the session's wait, otherwise
/// (`null`) the room's `{"t":"room","isNew":bool}` control message on joining the socket.
pub async fn session_is_new(addr: &str, s: &Value) -> bool {
    use futures::StreamExt;
    use tokio_tungstenite::tungstenite::Message as WsMessage;
    if let Some(b) = s["isNew"].as_bool() {
        return b;
    }
    assert!(s["isNew"].is_null(), "isNew is a bool or null: {s}");
    let url = format!(
        "ws://{addr}/v1/collab/{}?ticket={}&caps=ext,subdoc,links,live",
        s["room"].as_str().expect("room"),
        s["ticket"].as_str().expect("ticket"),
    );
    let (mut ws, _) = tokio_tungstenite::connect_async(url).await.expect("socket");
    let found = tokio::time::timeout(Duration::from_secs(20), async {
        while let Some(Ok(msg)) = ws.next().await {
            let WsMessage::Binary(data) = msg else {
                continue;
            };
            let mut d = DecoderV1::new(Cursor::new(&data));
            for m in MessageReader::new(&mut d).flatten() {
                if let Message::Custom(protocol::MSG_CONTROL, body) = m {
                    let c: Value = serde_json::from_slice(&body).expect("control json");
                    if c["t"] == "room" {
                        return c["isNew"].as_bool();
                    }
                }
            }
        }
        None
    })
    .await;
    found
        .ok()
        .flatten()
        .expect("the room's join message says whether the canvas is new")
}
