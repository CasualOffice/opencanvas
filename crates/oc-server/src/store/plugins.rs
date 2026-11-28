// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

//! Plugin store tables (PLUG-03, migration 0015, ADR-083): accepted indexes, verified
//! packages, per-host installs, policy and requests. Configuration, not documents. Redis-only
//! storage has none (plugins are refused at start there, as links and automation).

use sqlx::Row;

use super::Store;

/// One host's install of one plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstallRow {
    pub host_id: String,
    pub plugin_id: String,
    pub registry: String,
    pub version: String,
    /// The version before the last update (roll back), or empty.
    pub previous: String,
    /// A newer version waiting for an admin (it adds a permission or is a new major), or empty.
    pub pending: String,
    pub enabled: bool,
    pub pinned: bool,
    /// The permissions an admin accepted (flat names, `network:https://…`).
    pub approved: Vec<String>,
    /// `active`, `revoked` or `refused` (the last check's answer).
    pub state: String,
    pub reason: String,
    pub installed_by: String,
    pub installed_at: i64,
    pub updated_at: i64,
}

/// A person's request for a plugin.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestRow {
    pub id: String,
    pub host_id: String,
    pub registry: String,
    pub plugin_id: String,
    pub user_id: String,
    pub user_name: String,
    pub reason: String,
    /// `open`, `approved`, `declined`, `closed`.
    pub state: String,
    pub answer: String,
    pub created_at: i64,
    pub closed_at: i64,
}

fn int(r: &sqlx::any::AnyRow, i: usize) -> anyhow::Result<i64> {
    Ok(r.try_get::<i64, _>(i)
        .or_else(|_| r.try_get::<i32, _>(i).map(i64::from))?)
}

const INSTALL_COLS: &str = "host_id, plugin_id, registry, version, previous, pending, enabled, pinned, approved, state, reason, installed_by, installed_at, updated_at";
const REQUEST_COLS: &str = "id, host_id, registry, plugin_id, user_id, user_name, reason, state, answer, created_at, closed_at";

fn install_row(r: &sqlx::any::AnyRow) -> anyhow::Result<InstallRow> {
    let approved: String = r.try_get(8)?;
    Ok(InstallRow {
        host_id: r.try_get(0)?,
        plugin_id: r.try_get(1)?,
        registry: r.try_get(2)?,
        version: r.try_get(3)?,
        previous: r.try_get(4)?,
        pending: r.try_get(5)?,
        enabled: int(r, 6)? != 0,
        pinned: int(r, 7)? != 0,
        approved: serde_json::from_str(&approved).unwrap_or_default(),
        state: r.try_get(9)?,
        reason: r.try_get(10)?,
        installed_by: r.try_get(11)?,
        installed_at: int(r, 12)?,
        updated_at: int(r, 13)?,
    })
}

fn request_row(r: &sqlx::any::AnyRow) -> anyhow::Result<RequestRow> {
    Ok(RequestRow {
        id: r.try_get(0)?,
        host_id: r.try_get(1)?,
        registry: r.try_get(2)?,
        plugin_id: r.try_get(3)?,
        user_id: r.try_get(4)?,
        user_name: r.try_get(5)?,
        reason: r.try_get(6)?,
        state: r.try_get(7)?,
        answer: r.try_get(8)?,
        created_at: int(r, 9)?,
        closed_at: int(r, 10)?,
    })
}

impl Store {
    /// Whether this storage can hold the plugin store (a database, not Redis-only).
    pub fn plugins_supported(&self) -> bool {
        self.kv.is_none()
    }

    /// Every accepted index: (registry, version, hash, body).
    pub async fn plugin_indexes(&self) -> anyhow::Result<Vec<(String, u64, String, Vec<u8>)>> {
        let rs = sqlx::query("SELECT registry, version, hash, body FROM plugin_index")
            .fetch_all(&self.pool)
            .await?;
        rs.iter()
            .map(|r| {
                Ok((
                    r.try_get(0)?,
                    int(r, 1)? as u64,
                    r.try_get(2)?,
                    r.try_get(3)?,
                ))
            })
            .collect()
    }

    /// Stores a newer index for `registry`. Only replaces an older version, so two nodes that
    /// fetched different versions keep the newer one.
    pub async fn plugin_index_put(
        &self,
        registry: &str,
        version: u64,
        hash: &str,
        body: &[u8],
        now: i64,
    ) -> anyhow::Result<()> {
        let _w = self.write_turn().await;
        let n = sqlx::query(
            "UPDATE plugin_index SET version = ?, hash = ?, body = ?, fetched_at = ? WHERE registry = ? AND version < ?",
        )
        .bind(version as i64)
        .bind(hash)
        .bind(body.to_vec())
        .bind(now)
        .bind(registry)
        .bind(version as i64)
        .execute(&self.pool)
        .await?
        .rows_affected();
        if n == 0 {
            // Absent (or already this version or newer): insert, ignoring a row another node
            // wrote first.
            let _ = sqlx::query(
                "INSERT INTO plugin_index (registry, version, hash, body, fetched_at) VALUES (?, ?, ?, ?, ?)",
            )
            .bind(registry)
            .bind(version as i64)
            .bind(hash)
            .bind(body.to_vec())
            .bind(now)
            .execute(&self.pool)
            .await;
        }
        Ok(())
    }

    pub async fn plugin_package(&self, pkg: &str) -> anyhow::Result<Option<Vec<u8>>> {
        let r = sqlx::query("SELECT body FROM plugin_packages WHERE pkg = ?")
            .bind(pkg)
            .fetch_optional(&self.pool)
            .await?;
        Ok(match r {
            Some(r) => Some(r.try_get(0)?),
            None => None,
        })
    }

    /// Keeps a verified package (once per `id@version`).
    pub async fn plugin_package_put(
        &self,
        pkg: &str,
        registry: &str,
        manifest: &str,
        body: &[u8],
        now: i64,
    ) -> anyhow::Result<()> {
        let _w = self.write_turn().await;
        let exists = sqlx::query("SELECT 1 FROM plugin_packages WHERE pkg = ?")
            .bind(pkg)
            .fetch_optional(&self.pool)
            .await?
            .is_some();
        if !exists {
            let _ = sqlx::query(
                "INSERT INTO plugin_packages (pkg, registry, manifest, body, added_at) VALUES (?, ?, ?, ?, ?)",
            )
            .bind(pkg)
            .bind(registry)
            .bind(manifest)
            .bind(body.to_vec())
            .bind(now)
            .execute(&self.pool)
            .await;
        }
        Ok(())
    }

    /// Drops packages no install uses as its version, previous or pending version, and
    /// uploads older than a day that nothing installed.
    pub async fn plugin_packages_gc(&self, now: i64) -> anyhow::Result<u64> {
        let installs = self.plugin_installs().await?;
        let keep: std::collections::BTreeSet<String> = installs
            .iter()
            .flat_map(|i| {
                [&i.version, &i.previous, &i.pending]
                    .into_iter()
                    .filter(|v| !v.is_empty())
                    .map(|v| format!("{}@{v}", i.plugin_id))
                    .collect::<Vec<_>>()
            })
            .collect();
        let rs = sqlx::query("SELECT pkg, added_at FROM plugin_packages")
            .fetch_all(&self.pool)
            .await?;
        let mut n = 0;
        for r in rs {
            let pkg: String = r.try_get(0)?;
            if !keep.contains(&pkg) && int(&r, 1)? < now - 86_400 {
                let _w = self.write_turn().await;
                n += sqlx::query("DELETE FROM plugin_packages WHERE pkg = ?")
                    .bind(pkg)
                    .execute(&self.pool)
                    .await?
                    .rows_affected();
            }
        }
        Ok(n)
    }

    pub async fn plugin_installs(&self) -> anyhow::Result<Vec<InstallRow>> {
        let rs = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {INSTALL_COLS} FROM plugin_installs ORDER BY host_id, plugin_id"
        )))
        .fetch_all(&self.pool)
        .await?;
        rs.iter().map(install_row).collect()
    }

    /// Writes an install (replacing the host's row for that plugin) in one transaction.
    pub async fn plugin_install_put(&self, i: &InstallRow) -> anyhow::Result<()> {
        let _w = self.write_turn().await;
        let mut tx = self.pool.begin().await?;
        sqlx::query("DELETE FROM plugin_installs WHERE host_id = ? AND plugin_id = ?")
            .bind(&i.host_id)
            .bind(&i.plugin_id)
            .execute(&mut *tx)
            .await?;
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "INSERT INTO plugin_installs ({INSTALL_COLS}) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"
        )))
        .bind(&i.host_id)
        .bind(&i.plugin_id)
        .bind(&i.registry)
        .bind(&i.version)
        .bind(&i.previous)
        .bind(&i.pending)
        .bind(i.enabled as i32)
        .bind(i.pinned as i32)
        .bind(serde_json::to_string(&i.approved)?)
        .bind(&i.state)
        .bind(&i.reason)
        .bind(&i.installed_by)
        .bind(i.installed_at)
        .bind(i.updated_at)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }

    pub async fn plugin_install_delete(
        &self,
        host_id: &str,
        plugin_id: &str,
    ) -> anyhow::Result<bool> {
        let _w = self.write_turn().await;
        Ok(
            sqlx::query("DELETE FROM plugin_installs WHERE host_id = ? AND plugin_id = ?")
                .bind(host_id)
                .bind(plugin_id)
                .execute(&self.pool)
                .await?
                .rows_affected()
                > 0,
        )
    }

    pub async fn plugin_policy(&self, host_id: &str) -> anyhow::Result<Option<String>> {
        let r = sqlx::query("SELECT body FROM plugin_policy WHERE host_id = ?")
            .bind(host_id)
            .fetch_optional(&self.pool)
            .await?;
        Ok(match r {
            Some(r) => Some(r.try_get(0)?),
            None => None,
        })
    }

    pub async fn plugin_policy_put(
        &self,
        host_id: &str,
        body: &str,
        now: i64,
    ) -> anyhow::Result<()> {
        let _w = self.write_turn().await;
        let mut tx = self.pool.begin().await?;
        sqlx::query("DELETE FROM plugin_policy WHERE host_id = ?")
            .bind(host_id)
            .execute(&mut *tx)
            .await?;
        sqlx::query("INSERT INTO plugin_policy (host_id, body, updated_at) VALUES (?, ?, ?)")
            .bind(host_id)
            .bind(body)
            .bind(now)
            .execute(&mut *tx)
            .await?;
        tx.commit().await?;
        Ok(())
    }

    /// A host's requests, newest first; drops those older than 90 days.
    pub async fn plugin_requests(
        &self,
        host_id: &str,
        now: i64,
    ) -> anyhow::Result<Vec<RequestRow>> {
        {
            let _w = self.write_turn().await;
            sqlx::query("DELETE FROM plugin_requests WHERE created_at < ?")
                .bind(now - 90 * 86_400)
                .execute(&self.pool)
                .await?;
        }
        let rs = sqlx::query(sqlx::AssertSqlSafe(format!(
            "SELECT {REQUEST_COLS} FROM plugin_requests WHERE host_id = ? ORDER BY created_at DESC LIMIT 500"
        )))
        .bind(host_id)
        .fetch_all(&self.pool)
        .await?;
        rs.iter().map(request_row).collect()
    }

    pub async fn plugin_request_put(&self, r: &RequestRow) -> anyhow::Result<()> {
        let _w = self.write_turn().await;
        let mut tx = self.pool.begin().await?;
        sqlx::query("DELETE FROM plugin_requests WHERE id = ?")
            .bind(&r.id)
            .execute(&mut *tx)
            .await?;
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "INSERT INTO plugin_requests ({REQUEST_COLS}) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?, ?, ?)"
        )))
        .bind(&r.id)
        .bind(&r.host_id)
        .bind(&r.registry)
        .bind(&r.plugin_id)
        .bind(&r.user_id)
        .bind(&r.user_name)
        .bind(&r.reason)
        .bind(&r.state)
        .bind(&r.answer)
        .bind(r.created_at)
        .bind(r.closed_at)
        .execute(&mut *tx)
        .await?;
        tx.commit().await?;
        Ok(())
    }
}
