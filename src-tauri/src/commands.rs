//! Tauri commands: thin wrappers over [`MailService`].  Types and signatures
//! are exported to `src/lib/api/bindings.ts` by tauri-specta.

use std::collections::HashMap;

use tauri::{AppHandle, State};
use tokushi_core::account::{presets, Account, AccountPreset, ProviderKind, SyncLookback, SyncSettings};
use tokushi_core::provider::FlagChange;
use tokushi_core::types::{
    Draft, DraftInput, Folder, MessageBody, MessageQuery, MessageSummary, MessageTags, NewPasswordAccount,
    OutgoingInput,
    SyncStatus,
};
use tokushi_core::ApiError;

use crate::{graph_flags, oauth, AppState};

type Res<T> = Result<T, ApiError>;

// ── Accounts ─────────────────────────────────────────────────────────────────

#[tauri::command]
#[specta::specta]
pub async fn list_accounts(state: State<'_, AppState>) -> Res<Vec<Account>> {
    state.service.accounts().await
}

#[tauri::command]
#[specta::specta]
pub fn account_presets() -> Vec<AccountPreset> {
    presets()
}

/// Browser sign-in to Outlook / Microsoft 365.
#[tauri::command]
#[specta::specta]
pub async fn add_microsoft_account(app: AppHandle, sync_lookback: SyncLookback) -> Res<Account> {
    oauth::add_microsoft_account(&app, sync_lookback).await
}

/// Verify the IMAP/SMTP settings and add the account.
#[tauri::command]
#[specta::specta]
pub async fn add_password_account(state: State<'_, AppState>, input: NewPasswordAccount) -> Res<Account> {
    state.service.add_password_account(input).await
}

/// Sign in again to a Microsoft account (expired session or new permissions).
#[tauri::command]
#[specta::specta]
pub async fn reauthorize_microsoft(app: AppHandle, account_id: String) -> Res<()> {
    oauth::reauthorize_microsoft(&app, &account_id).await
}

#[tauri::command]
#[specta::specta]
pub async fn update_password(state: State<'_, AppState>, account_id: String, password: String) -> Res<()> {
    state.service.update_password(&account_id, &password).await
}

#[tauri::command]
#[specta::specta]
pub async fn remove_account(state: State<'_, AppState>, account_id: String) -> Res<()> {
    state.service.remove_account(&account_id).await
}

// ── Sync ─────────────────────────────────────────────────────────────────────

#[tauri::command]
#[specta::specta]
pub async fn get_sync_settings(state: State<'_, AppState>, account_id: String) -> Res<SyncSettings> {
    state.service.sync_settings(&account_id).await
}

#[tauri::command]
#[specta::specta]
pub async fn update_sync_settings(state: State<'_, AppState>, settings: SyncSettings) -> Res<()> {
    state.service.update_sync_settings(settings).await
}

/// Sync one folder (e.g. the user just opened it) or, with no folder, the whole account.
#[tauri::command]
#[specta::specta]
pub async fn sync_now(state: State<'_, AppState>, account_id: String, folder_id: Option<String>) -> Res<()> {
    state.service.sync_now(&account_id, folder_id).await;
    Ok(())
}

#[tauri::command]
#[specta::specta]
pub fn get_sync_status(state: State<'_, AppState>, account_id: String) -> SyncStatus {
    state.service.sync_status(&account_id)
}

// ── Folders and messages ─────────────────────────────────────────────────────

#[tauri::command]
#[specta::specta]
pub async fn list_folders(state: State<'_, AppState>, account_id: String) -> Res<Vec<Folder>> {
    state.service.folders(&account_id).await
}

/// Cached messages, sorted and filtered by `query`.  Background sync keeps
/// the cache current.
#[tauri::command]
#[specta::specta]
pub async fn list_messages(
    state: State<'_, AppState>,
    account_id: String,
    folder_id: String,
    query: MessageQuery,
    offset: u32,
    limit: u32,
) -> Res<Vec<MessageSummary>> {
    state.service.messages(&account_id, &folder_id, query, offset, limit).await
}

#[tauri::command]
#[specta::specta]
pub async fn get_message_body(state: State<'_, AppState>, message_id: i64) -> Res<MessageBody> {
    state.service.message_body(message_id).await
}

/// `cid` → `data:` URI for the message's inline images (fast; cached with the body).
#[tauri::command]
#[specta::specta]
pub async fn get_message_images(state: State<'_, AppState>, message_id: i64) -> Res<HashMap<String, String>> {
    state.service.message_images(message_id).await
}

#[tauri::command]
#[specta::specta]
pub async fn set_message_read(state: State<'_, AppState>, message_id: i64, read: bool) -> Res<()> {
    state.service.set_flag(message_id, FlagChange::Read(read)).await
}

#[tauri::command]
#[specta::specta]
pub async fn set_message_flagged(state: State<'_, AppState>, message_id: i64, flagged: bool) -> Res<()> {
    state.service.set_flag(message_id, FlagChange::Flagged(flagged)).await
}

#[tauri::command]
#[specta::specta]
pub async fn set_message_pinned(state: State<'_, AppState>, message_id: i64, pinned: bool) -> Res<()> {
    state.service.set_flag(message_id, FlagChange::Pinned(pinned)).await
}

/// "Mark as complete" (completing also clears the follow-up flag).
#[tauri::command]
#[specta::specta]
pub async fn set_message_completed(state: State<'_, AppState>, message_id: i64, completed: bool) -> Res<()> {
    state.service.set_flag(message_id, FlagChange::Completed(completed)).await?;

    // Temporary Outlook-only Graph write; removed with the Graph provider (phase 5).
    let msg = state.service.store().message(message_id).await?;
    if let Some(msg) = msg {
        let account = state.service.store().account(&msg.summary.account_id).await?;
        if let (Some(account), Some(mid)) = (account, msg.summary.internet_message_id) {
            if account.provider == ProviderKind::Outlook {
                let status = if completed { "complete" } else { "notFlagged" };
                graph_flags::set_follow_up(state.service.secrets().clone(), &account.id, &mid, status).await;
            }
        }
    }
    Ok(())
}

/// Move to Trash (or delete permanently if already in Trash).
#[tauri::command]
#[specta::specta]
pub async fn delete_message(state: State<'_, AppState>, message_id: i64) -> Res<()> {
    state.service.delete_message(message_id).await
}

/// Drop cached bodies and images (they re-download on open).
#[tauri::command]
#[specta::specta]
pub async fn clear_message_cache(state: State<'_, AppState>, account_id: String) -> Res<()> {
    state.service.clear_body_cache(&account_id).await
}

// ── Drafts and sending ───────────────────────────────────────────────────────

#[tauri::command]
#[specta::specta]
pub async fn load_drafts(state: State<'_, AppState>, account_id: String) -> Res<Vec<Draft>> {
    state.service.drafts(&account_id).await
}

#[tauri::command]
#[specta::specta]
pub async fn save_draft(state: State<'_, AppState>, draft: DraftInput) -> Res<()> {
    state.service.save_draft(draft).await
}

#[tauri::command]
#[specta::specta]
pub async fn delete_draft(state: State<'_, AppState>, account_id: String, id: String) -> Res<()> {
    state.service.delete_draft(&account_id, &id).await
}

/// Send a message; returns the outbox id.
#[tauri::command]
#[specta::specta]
pub async fn send_message(state: State<'_, AppState>, message: OutgoingInput) -> Res<String> {
    state.service.send(message).await
}

// ── Preferences and tags ─────────────────────────────────────────────────────

#[tauri::command]
#[specta::specta]
pub async fn get_all_prefs(state: State<'_, AppState>) -> Res<HashMap<String, serde_json::Value>> {
    state.service.prefs().await
}

#[tauri::command]
#[specta::specta]
pub async fn set_pref(state: State<'_, AppState>, key: String, value: serde_json::Value) -> Res<()> {
    state.service.set_pref(&key, &value).await
}

#[tauri::command]
#[specta::specta]
pub async fn list_message_tags(state: State<'_, AppState>) -> Res<Vec<MessageTags>> {
    state.service.tags().await
}

/// Replace a message's tags (an empty list removes them).
#[tauri::command]
#[specta::specta]
pub async fn set_message_tags(state: State<'_, AppState>, message_id: i64, tags: Vec<String>) -> Res<()> {
    state.service.set_tags(message_id, &tags).await
}
