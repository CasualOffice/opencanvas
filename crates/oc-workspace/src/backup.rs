// SPDX-License-Identifier: Apache-2.0
// Copyright 2026 CasualOffice

//! Backups (WS-20, docs/40 §4.9): one `.tar.zst` in `<data>/backups` with a consistent copy of
//! the SQLite database (`VACUUM INTO`), every file (canvas versions and uploads) and a manifest.
//! Made on demand ("Back up now") and on a schedule (daily, or weekly on Sunday, at a whole hour
//! UTC), keeping the newest N. `opencanvas-workspace admin restore <file>` puts one back into an
//! empty data folder. The generated secrets are not in the archive: keep `<data>/secrets` with
//! it. With MySQL or MariaDB the database is backed up with its own tools.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::{Duration, UNIX_EPOCH};

use anyhow::Context;
use serde_json::json;

use crate::Ws;
use crate::config::WsConfig;
use crate::settings::{Backups, Settings};
use crate::util::now_ms;

const FORMAT: &str = "opencanvas-workspace-backup";
const EXT: &str = ".tar.zst";
const DAY: i64 = 86_400_000;
const HOUR: i64 = 3_600_000;

/// One backup at a time per process (scheduled and manual).
static RUNNING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

pub fn dir(cfg: &WsConfig) -> PathBuf {
    cfg.data_dir.join("backups")
}

/// A backup in `<data>/backups`: an archive, or a folder made by 0.4.4's "Back up now".
#[derive(Debug, Clone)]
pub struct Entry {
    pub name: String,
    pub bytes: u64,
    pub modified_ms: i64,
    pub archive: bool,
}

fn dir_bytes(p: &Path) -> u64 {
    std::fs::read_dir(p)
        .map(|it| {
            it.flatten()
                .map(|e| match e.file_type() {
                    Ok(t) if t.is_dir() => dir_bytes(&e.path()),
                    Ok(_) => e.metadata().map(|m| m.len()).unwrap_or(0),
                    Err(_) => 0,
                })
                .sum()
        })
        .unwrap_or(0)
}

/// Backups, newest first.
pub fn list(cfg: &WsConfig) -> Vec<Entry> {
    let mut v: Vec<Entry> = std::fs::read_dir(dir(cfg))
        .map(|it| {
            it.flatten()
                .filter_map(|e| {
                    let name = e.file_name().to_string_lossy().into_owned();
                    let meta = e.metadata().ok()?;
                    let modified_ms = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map(|d| d.as_millis() as i64)
                        .unwrap_or(0);
                    if meta.is_file() && name.ends_with(EXT) && !name.starts_with('.') {
                        Some(Entry {
                            name,
                            bytes: meta.len(),
                            modified_ms,
                            archive: true,
                        })
                    } else if meta.is_dir() && e.path().join("manifest.json").is_file() {
                        Some(Entry {
                            bytes: dir_bytes(&e.path()),
                            name,
                            modified_ms,
                            archive: false,
                        })
                    } else {
                        None
                    }
                })
                .collect()
        })
        .unwrap_or_default();
    v.sort_by(|a, b| {
        b.modified_ms
            .cmp(&a.modified_ms)
            .then_with(|| b.name.cmp(&a.name))
    });
    v
}

/// The path of an archive by its listed name; `None` for anything else (no paths, no folders).
pub fn archive_path(cfg: &WsConfig, name: &str) -> Option<PathBuf> {
    let ok = name.ends_with(EXT)
        && !name.starts_with('.')
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_' || b == b'.');
    let p = dir(cfg).join(name);
    (ok && p.is_file()).then_some(p)
}

/// The most recent scheduled time at or before `t`.
fn slot_at_or_before(b: &Backups, t: i64) -> i64 {
    let day = t.div_euclid(DAY) * DAY;
    let mut s = day + b.hour * HOUR;
    if s > t {
        s -= DAY;
    }
    if b.schedule == "weekly" {
        // 1970-01-01 was a Thursday: day n is a Sunday when (n + 4) % 7 == 0.
        let back = (s.div_euclid(DAY) + 4).rem_euclid(7);
        s -= back * DAY;
    }
    s
}

/// The first scheduled time after `after`; `None` when scheduled backups are off.
pub fn next_run(b: &Backups, after: i64) -> Option<i64> {
    if !b.enabled {
        return None;
    }
    let step = if b.schedule == "weekly" { 7 * DAY } else { DAY };
    Some(slot_at_or_before(b, after) + step)
}

fn slug(org: &str) -> String {
    let mut s = String::new();
    for c in org.to_lowercase().chars() {
        if c.is_ascii_alphanumeric() {
            s.push(c);
        } else if !s.ends_with('-') && !s.is_empty() {
            s.push('-');
        }
        if s.len() >= 30 {
            break;
        }
    }
    let s = s.trim_end_matches('-').to_string();
    if s.is_empty() { "opencanvas".into() } else { s }
}

/// `2026-11-28-0200` in UTC.
fn stamp(ms: i64) -> String {
    let r = crate::util::rfc3339(ms); // 2026-11-28T02:00:00Z
    format!("{}-{}{}", &r[..10], &r[11..13], &r[14..16])
}

/// What a finished backup reports.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Made {
    pub name: String,
    pub bytes: u64,
    pub ms: i64,
    pub at: i64,
}

/// Copies `src` (a folder) into the archive under `prefix`, skipping half-written files.
fn add_dir<W: Write>(t: &mut tar::Builder<W>, src: &Path, prefix: &str) -> std::io::Result<()> {
    let mut entries: Vec<_> = std::fs::read_dir(src)?.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().into_owned();
        let path = format!("{prefix}/{name}");
        let ft = e.file_type()?;
        if ft.is_dir() {
            add_dir(t, &e.path(), &path)?;
        } else if ft.is_file() && !name.contains(".tmp-") {
            t.append_path_with_name(e.path(), &path)?;
        }
    }
    Ok(())
}

/// Writes `<data>/backups/<org>-<time>.tar.zst`: the manifest, `workspace.db` and `files/`.
/// The archive is written beside its final name and renamed into place when complete.
pub async fn run(ws: &Ws, now: i64, by: Option<&str>) -> anyhow::Result<Made> {
    anyhow::ensure!(
        ws.db.sqlite,
        "with MySQL or MariaDB, back up the database with its own tools (mysqldump) and the data volume's files/ folder"
    );
    let _one = RUNNING.lock().await;
    let started = std::time::Instant::now();
    let root = dir(&ws.cfg);
    tokio::fs::create_dir_all(&root).await?;
    let org = crate::mail::org(ws).await;
    let base = format!("{}-{}", slug(&org), stamp(now));
    let mut name = format!("{base}{EXT}");
    let mut n = 2;
    while root.join(&name).exists() {
        name = format!("{base}-{n}{EXT}");
        n += 1;
    }
    let work = root.join(format!(".tmp-{}", crate::util::token(6)));
    tokio::fs::create_dir_all(&work).await?;
    let result = async {
        let db_copy = work.join("workspace.db");
        let quoted = db_copy.display().to_string().replace('\'', "''");
        sqlx::query(sqlx::AssertSqlSafe(format!("VACUUM INTO '{quoted}'")))
            .execute(&ws.db.pool)
            .await
            .context("copying the database (VACUUM INTO)")?;
        let manifest = json!({
            "format": FORMAT, "formatVersion": 1, "version": env!("CARGO_PKG_VERSION"),
            "createdAt": now, "by": by, "database": "sqlite", "secrets": false,
        });
        let (files, partial, finished) = (
            ws.cfg.files_dir(),
            root.join(format!(".{name}.partial")),
            root.join(&name),
        );
        tokio::task::spawn_blocking(move || -> anyhow::Result<u64> {
            let out = std::fs::File::create(&partial)?;
            let z = zstd::Encoder::new(out, 3)?;
            let mut t = tar::Builder::new(z);
            t.mode(tar::HeaderMode::Deterministic);
            let m = serde_json::to_vec_pretty(&manifest)?;
            let mut h = tar::Header::new_gnu();
            h.set_size(m.len() as u64);
            h.set_mode(0o644);
            h.set_mtime((now / 1000).max(0) as u64);
            t.append_data(&mut h, "manifest.json", m.as_slice())?;
            t.append_path_with_name(&db_copy, "workspace.db")?;
            if files.is_dir() {
                add_dir(&mut t, &files, "files")?;
            }
            let out = t.into_inner()?.finish()?;
            out.sync_all()?;
            let bytes = out.metadata()?.len();
            drop(out);
            std::fs::rename(&partial, &finished)?;
            Ok(bytes)
        })
        .await?
    }
    .await;
    let _ = tokio::fs::remove_dir_all(&work).await;
    let _ = tokio::fs::remove_file(root.join(format!(".{name}.partial"))).await;
    let ms = started.elapsed().as_millis() as i64;
    let last = match &result {
        Ok(bytes) => json!({"at": now, "ok": true, "name": name, "bytes": bytes, "ms": ms}),
        Err(e) => json!({"at": now, "ok": false, "error": e.to_string(), "ms": ms}),
    };
    ws.db.set_meta("backup_last", &last.to_string()).await?;
    let bytes = result?;
    tracing::info!(backup = %name, bytes, ms, "backup written");
    let (s, _) = Settings::load(&ws.db, &ws.cfg).await?;
    prune(&ws.cfg, s.backups.keep);
    Ok(Made {
        name,
        bytes,
        ms,
        at: now,
    })
}

/// Keeps the newest `keep` archives (folders from older releases are left alone).
fn prune(cfg: &WsConfig, keep: i64) {
    let archives: Vec<Entry> = list(cfg).into_iter().filter(|e| e.archive).collect();
    for old in archives.iter().skip(keep.max(1) as usize) {
        match std::fs::remove_file(dir(cfg).join(&old.name)) {
            Ok(()) => tracing::info!(backup = %old.name, "old backup removed"),
            Err(e) => tracing::warn!(backup = %old.name, error = %e, "old backup not removed"),
        }
    }
}

/// The last run, as stored: `{at, ok, name?, bytes?, ms, error?}`.
pub async fn last(ws: &Ws) -> serde_json::Value {
    ws.db
        .meta("backup_last")
        .await
        .ok()
        .flatten()
        .and_then(|v| serde_json::from_str(&v).ok())
        .unwrap_or(serde_json::Value::Null)
}

/// One scheduler step at `now`: makes a backup when a scheduled time has passed since the last
/// step. The first step only notes the time, so a fresh start never backs up at once.
pub async fn tick(ws: &Ws, now: i64) -> anyhow::Result<Option<String>> {
    if !ws.db.sqlite {
        return Ok(None);
    }
    let (s, _) = Settings::load(&ws.db, &ws.cfg).await?;
    if !s.backups.enabled {
        ws.db.set_meta("backup_slot", "").await?;
        return Ok(None);
    }
    let slot = slot_at_or_before(&s.backups, now);
    let seen: Option<i64> = ws
        .db
        .meta("backup_slot")
        .await?
        .and_then(|v| v.parse().ok());
    if seen.is_some_and(|v| v >= slot) {
        return Ok(None);
    }
    ws.db.set_meta("backup_slot", &slot.to_string()).await?;
    if seen.is_none() {
        return Ok(None);
    }
    Ok(Some(run(ws, now, None).await?.name))
}

/// Checks the schedule once a minute.
pub fn spawn(ws: Ws) {
    tokio::spawn(async move {
        let mut every = tokio::time::interval(Duration::from_secs(60));
        every.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            every.tick().await;
            if let Err(e) = tick(&ws, now_ms()).await {
                tracing::warn!(error = %e, "scheduled backup failed");
            }
        }
    });
}

// ---------------------------------------------------------------- restore

/// What `restore` did.
#[derive(Debug)]
pub struct Restored {
    pub manifest: serde_json::Value,
    pub database: PathBuf,
    /// Where the data that was there before went (`--force`).
    pub moved_aside: Option<PathBuf>,
}

/// The SQLite file of a `sqlite://…` URL.
fn sqlite_path(url: &str) -> Option<PathBuf> {
    let rest = url
        .strip_prefix("sqlite://")
        .or_else(|| url.strip_prefix("sqlite:"))?;
    let p = rest.split('?').next()?;
    (!p.is_empty() && p != ":memory:").then(|| PathBuf::from(p))
}

fn is_nonempty_dir(p: &Path) -> bool {
    std::fs::read_dir(p).is_ok_and(|mut d| d.next().is_some())
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for e in std::fs::read_dir(from)? {
        let e = e?;
        let t = e.file_type()?;
        if t.is_dir() {
            copy_dir(&e.path(), &to.join(e.file_name()))?;
        } else if t.is_file() {
            std::fs::copy(e.path(), to.join(e.file_name()))?;
        }
    }
    Ok(())
}

/// Unpacks a backup (an archive, or a folder from 0.4.4's "Back up now") into `into`.
fn unpack(src: &Path, into: &Path) -> anyhow::Result<()> {
    std::fs::create_dir_all(into)?;
    if src.is_dir() {
        copy_dir(src, into)?;
        return Ok(());
    }
    let f = std::fs::File::open(src).with_context(|| format!("opening {}", src.display()))?;
    let mut a = tar::Archive::new(zstd::Decoder::new(f)?);
    a.set_preserve_permissions(false);
    for e in a.entries().context("not a backup archive (.tar.zst)")? {
        let mut e = e.context("not a backup archive (.tar.zst)")?;
        let path = e.path()?.into_owned();
        let ok = path
            .components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
            && matches!(
                e.header().entry_type(),
                tar::EntryType::Regular | tar::EntryType::Directory
            );
        anyhow::ensure!(ok, "unexpected entry {} in the archive", path.display());
        e.unpack_in(into)?;
    }
    Ok(())
}

/// Restores a backup into the configured data folder (the server must be stopped). The folder
/// must have no database and no files yet, unless `force`: then what is there is moved to
/// `<data>/pre-restore-<time>/` first. The archive is checked and unpacked beside the data
/// before anything is moved, and the database is migrated to this version.
pub async fn restore(cfg: &WsConfig, src: &Path, force: bool) -> anyhow::Result<Restored> {
    let db_path = sqlite_path(&cfg.database_url).ok_or_else(|| {
        anyhow::anyhow!(
            "restore puts back the SQLite database; with MySQL or MariaDB restore the database with its own tools and copy files/ into the data folder"
        )
    })?;
    let files = cfg.files_dir();
    let occupied = db_path.exists() || is_nonempty_dir(&files);
    if occupied && !force {
        anyhow::bail!(
            "{} already has data. Restore into an empty data folder, or add --force to move the current data aside first",
            cfg.data_dir.display()
        );
    }
    std::fs::create_dir_all(&cfg.data_dir)?;
    let work = cfg
        .data_dir
        .join(format!(".restore-{}", crate::util::token(6)));
    let (s, w) = (src.to_path_buf(), work.clone());
    let unpacked = tokio::task::spawn_blocking(move || unpack(&s, &w)).await?;
    let checked = async {
        unpacked?;
        let manifest: serde_json::Value = serde_json::from_slice(
            &std::fs::read(work.join("manifest.json")).context("the backup has no manifest")?,
        )?;
        anyhow::ensure!(
            manifest["format"] == FORMAT,
            "not an OpenCanvas Workspace backup"
        );
        anyhow::ensure!(
            work.join("workspace.db").is_file(),
            "the backup has no database"
        );
        // Opening it runs the migrations: a backup from a newer release is refused here.
        let url = format!("sqlite://{}?mode=rw", work.join("workspace.db").display());
        let db = crate::db::Db::connect(&url).await?;
        db.pool.close().await;
        for side in ["workspace.db-wal", "workspace.db-shm"] {
            let _ = std::fs::remove_file(work.join(side));
        }
        Ok(manifest)
    }
    .await;
    let manifest = match checked {
        Ok(m) => m,
        Err(e) => {
            let _ = std::fs::remove_dir_all(&work);
            return Err(e);
        }
    };
    let moved_aside = if occupied {
        let aside = cfg
            .data_dir
            .join(format!("pre-restore-{}", stamp(now_ms()).replace('-', "")));
        std::fs::create_dir_all(&aside)?;
        for (from, to) in [
            (db_path.clone(), aside.join("workspace.db")),
            (
                PathBuf::from(format!("{}-wal", db_path.display())),
                aside.join("workspace.db-wal"),
            ),
            (
                PathBuf::from(format!("{}-shm", db_path.display())),
                aside.join("workspace.db-shm"),
            ),
            (files.clone(), aside.join("files")),
        ] {
            if from.exists() {
                std::fs::rename(&from, &to)
                    .with_context(|| format!("moving {} aside", from.display()))?;
            }
        }
        Some(aside)
    } else {
        None
    };
    if let Some(parent) = db_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::rename(work.join("workspace.db"), &db_path)?;
    if work.join("files").is_dir() {
        if files.exists() {
            std::fs::remove_dir(&files).ok();
        }
        std::fs::rename(work.join("files"), &files)?;
    }
    let _ = std::fs::remove_dir_all(&work);
    Ok(Restored {
        manifest,
        database: db_path,
        moved_aside,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const SUNDAY: i64 = 1_795_910_400_000; // 2026-11-29 00:00 UTC

    fn b(schedule: &str, hour: i64) -> Backups {
        Backups {
            enabled: true,
            schedule: schedule.into(),
            hour,
            keep: 14,
        }
    }

    #[test]
    fn next_runs_are_daily_or_on_sundays_at_the_hour() {
        let d = b("daily", 2);
        assert_eq!(next_run(&d, SUNDAY), Some(SUNDAY + 2 * HOUR));
        assert_eq!(
            next_run(&d, SUNDAY + 2 * HOUR),
            Some(SUNDAY + DAY + 2 * HOUR)
        );
        assert_eq!(
            next_run(&d, SUNDAY + 5 * HOUR),
            Some(SUNDAY + DAY + 2 * HOUR)
        );
        let w = b("weekly", 0);
        // From Wednesday, the next Sunday midnight.
        assert_eq!(next_run(&w, SUNDAY + 3 * DAY), Some(SUNDAY + 7 * DAY));
        assert_eq!(next_run(&w, SUNDAY - 1), Some(SUNDAY));
        let off = Backups {
            enabled: false,
            ..d
        };
        assert_eq!(next_run(&off, SUNDAY), None);
    }

    #[test]
    fn names_and_paths() {
        assert_eq!(slug("Acme & Co."), "acme-co");
        assert_eq!(slug("  "), "opencanvas");
        assert_eq!(stamp(SUNDAY + 2 * HOUR), "2026-11-29-0200");
        assert_eq!(
            sqlite_path("sqlite:///data/workspace.db?mode=rwc"),
            Some(PathBuf::from("/data/workspace.db"))
        );
        assert_eq!(sqlite_path("mysql://x/y"), None);
    }
}
