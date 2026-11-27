use anyhow::Result;
use chrono::{Duration, Utc};
use serde::{Deserialize, Serialize};
use sqlx::SqlitePool;
use std::time;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum SyncLookback {
    #[serde(rename = "1_month")]  OneMonth,
    #[serde(rename = "3_months")] ThreeMonths,
    #[serde(rename = "6_months")] SixMonths,
    #[serde(rename = "1_year")]   OneYear,
    #[serde(rename = "all")]      All,
}

impl SyncLookback {
    pub fn from_str(s: &str) -> Self {
        match s {
            "1_month"  => Self::OneMonth,
            "6_months" => Self::SixMonths,
            "1_year"   => Self::OneYear,
            "all"      => Self::All,
            _          => Self::ThreeMonths,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::OneMonth    => "1_month",
            Self::ThreeMonths => "3_months",
            Self::SixMonths   => "6_months",
            Self::OneYear     => "1_year",
            Self::All         => "all",
        }
    }

    /// Returns an IMAP SINCE date string (e.g. "1-Jan-2024"), or None for All.
    pub fn since_date_string(self) -> Option<String> {
        let days = match self {
            Self::OneMonth    => 30,
            Self::ThreeMonths => 90,
            Self::SixMonths   => 180,
            Self::OneYear     => 365,
            Self::All         => return None,
        };
        let cutoff = Utc::now() - Duration::days(days);
        // IMAP date format: 1-Jan-2024 (non-zero-padded day, 3-letter month)
        Some(cutoff.format("%-d-%b-%Y").to_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum SyncMode {
    #[serde(rename = "instant")] Instant,
    #[serde(rename = "10_min")]  TenMin,
    #[serde(rename = "30_min")]  ThirtyMin,
    #[serde(rename = "1_hour")]  OneHour,
    #[serde(rename = "1_day")]   OneDay,
}

impl SyncMode {
    pub fn from_str(s: &str) -> Self {
        match s {
            "instant" => Self::Instant,
            "10_min"  => Self::TenMin,
            "1_hour"  => Self::OneHour,
            "1_day"   => Self::OneDay,
            _         => Self::ThirtyMin,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Instant   => "instant",
            Self::TenMin    => "10_min",
            Self::ThirtyMin => "30_min",
            Self::OneHour   => "1_hour",
            Self::OneDay    => "1_day",
        }
    }

    /// Polling interval. "Instant" uses 30 s as a fast-poll approximation.
    pub fn poll_interval(self) -> time::Duration {
        match self {
            Self::Instant   => time::Duration::from_secs(30),
            Self::TenMin    => time::Duration::from_secs(600),
            Self::ThirtyMin => time::Duration::from_secs(1800),
            Self::OneHour   => time::Duration::from_secs(3600),
            Self::OneDay    => time::Duration::from_secs(86400),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncSettings {
    pub account_id:    String,
    pub sync_lookback: SyncLookback,
    pub sync_mode:     SyncMode,
}

#[derive(Debug, Clone)]
pub struct SyncState {
    pub account_id:     String,
    pub folder_name:    String,
    pub last_uid:       u32,
    pub uid_validity:   u32,
    pub last_synced_at: Option<String>,
}

// ── DB helpers ────────────────────────────────────────────────────────────────

pub async fn get_sync_settings(pool: &SqlitePool, account_id: &str) -> Result<SyncSettings> {
    let row: Option<(String, String)> = sqlx::query_as(
        "SELECT sync_lookback, sync_mode FROM account_settings WHERE account_id = ?",
    )
    .bind(account_id)
    .fetch_optional(pool)
    .await?;

    let (lookback_str, mode_str) = row.unwrap_or_else(|| {
        ("3_months".to_string(), "30_min".to_string())
    });

    Ok(SyncSettings {
        account_id:    account_id.to_string(),
        sync_lookback: SyncLookback::from_str(&lookback_str),
        sync_mode:     SyncMode::from_str(&mode_str),
    })
}

pub async fn upsert_sync_settings(pool: &SqlitePool, settings: &SyncSettings) -> Result<()> {
    sqlx::query(
        "INSERT INTO account_settings (account_id, sync_lookback, sync_mode, updated_at)
         VALUES (?, ?, ?, datetime('now'))
         ON CONFLICT(account_id) DO UPDATE SET
           sync_lookback = excluded.sync_lookback,
           sync_mode     = excluded.sync_mode,
           updated_at    = excluded.updated_at",
    )
    .bind(&settings.account_id)
    .bind(settings.sync_lookback.as_str())
    .bind(settings.sync_mode.as_str())
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn get_sync_state(
    pool: &SqlitePool,
    account_id: &str,
    folder_name: &str,
) -> Result<Option<SyncState>> {
    let row: Option<(i64, i64, Option<String>)> = sqlx::query_as(
        "SELECT last_uid, uid_validity, last_synced_at
         FROM sync_state
         WHERE account_id = ? AND folder_name = ?",
    )
    .bind(account_id)
    .bind(folder_name)
    .fetch_optional(pool)
    .await?;

    Ok(row.map(|(last_uid, uid_validity, last_synced_at)| SyncState {
        account_id:    account_id.to_string(),
        folder_name:   folder_name.to_string(),
        last_uid:      last_uid as u32,
        uid_validity:  uid_validity as u32,
        last_synced_at,
    }))
}

/// Current time as RFC 3339 UTC (`2026-01-02T03:04:05Z`).  All stored
/// timestamps use UTC so string ordering matches time ordering.
pub fn now_rfc3339() -> String {
    Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// Most recent successful folder sync for an account, if any.
pub async fn get_last_synced_at(pool: &SqlitePool, account_id: &str) -> Result<Option<String>> {
    let row: (Option<String>,) = sqlx::query_as(
        "SELECT MAX(last_synced_at) FROM sync_state WHERE account_id = ?",
    )
    .bind(account_id)
    .fetch_one(pool)
    .await?;
    Ok(row.0)
}

pub async fn upsert_sync_state(pool: &SqlitePool, state: &SyncState) -> Result<()> {
    sqlx::query(
        "INSERT INTO sync_state (account_id, folder_name, last_uid, uid_validity, last_synced_at)
         VALUES (?, ?, ?, ?, ?)
         ON CONFLICT(account_id, folder_name) DO UPDATE SET
           last_uid       = excluded.last_uid,
           uid_validity   = excluded.uid_validity,
           last_synced_at = excluded.last_synced_at",
    )
    .bind(&state.account_id)
    .bind(&state.folder_name)
    .bind(state.last_uid as i64)
    .bind(state.uid_validity as i64)
    .bind(&state.last_synced_at)
    .execute(pool)
    .await?;
    Ok(())
}

pub async fn reset_sync_state_for_folder(
    pool: &SqlitePool,
    account_id: &str,
    folder_name: &str,
) -> Result<()> {
    let mut tx = pool.begin().await?;
    for sql in [
        "DELETE FROM messages       WHERE account_id = ? AND folder_name = ?",
        "DELETE FROM message_images WHERE account_id = ? AND folder_name = ?",
        "DELETE FROM sync_state     WHERE account_id = ? AND folder_name = ?",
        "DELETE FROM message_tags   WHERE account_id = ? AND folder_name = ?",
    ] {
        sqlx::query(sql).bind(account_id).bind(folder_name).execute(&mut *tx).await?;
    }
    tx.commit().await?;
    Ok(())
}
