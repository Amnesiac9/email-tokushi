//! Tauri commands: thin wrappers over [`MailService`].  Types and signatures
//! are exported to `src/lib/api/bindings.ts` by tauri-specta.

use std::collections::HashMap;

use tauri::{AppHandle, State};
use tokushi_core::account::{presets, Account, AccountOptions, AccountPreset, SyncLookback, SyncSettings};
use tokushi_core::calendar::{
    Calendar, CalendarEvent, CalendarStatus, EditScope, EventDetails, EventInput, EventPerson, FreeBusy, ImportResult, MeetingInvite,
    RsvpInput,
};
use tokushi_core::provider::FlagChange;
use tokushi_core::types::{
    DeletedMessage, Draft, DraftAttachment, DraftInput, Folder, FolderIdChange, FolderRef, MessageAttachment, MessageBody,
    MessageQuery, MessageSummary, MessageTags, NewPasswordAccount, OutboxItem, OutgoingInput, PersonResult, ReportKind, SearchRequest,
    SearchResults, SyncStatus, TagDefinition, TrashedDraft,
};
use tokushi_core::events::{CoreEvent, EventSink};
use tokushi_core::ApiError;
use tokushi_translate::{DownloadedLanguage, TranslationFiles};

use crate::{dropped, events, files, oauth, print, spelling, tray, AppState};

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
pub async fn add_microsoft_account(app: AppHandle, sync_lookback: SyncLookback, use_mail: bool, use_calendar: bool) -> Res<Account> {
    oauth::add_microsoft_account(&app, sync_lookback, use_mail, use_calendar).await
}

/// Name an account and choose what it's used for (mail, calendar).
#[tauri::command]
#[specta::specta]
pub async fn set_account_options(state: State<'_, AppState>, account_id: String, options: AccountOptions) -> Res<Account> {
    state.service.set_account_options(&account_id, options).await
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

/// Where an account's calendars are (CalDAV URLs); empty finds them automatically.
#[tauri::command]
#[specta::specta]
pub async fn set_calendar_url(state: State<'_, AppState>, account_id: String, url: Option<String>) -> Res<()> {
    state.service.set_calendar_url(&account_id, url).await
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

/// Several folders' cached messages as one list (the unified inbox).
#[tauri::command]
#[specta::specta]
pub async fn list_unified_messages(
    state: State<'_, AppState>,
    folders: Vec<FolderRef>,
    query: MessageQuery,
    offset: u32,
    limit: u32,
) -> Res<Vec<MessageSummary>> {
    state.service.unified_messages(&folders, query, offset, limit).await
}


/// Attach a file (base64) to a draft; it's sent (and saved to the server
/// draft) with it.
#[tauri::command]
#[specta::specta]
pub async fn add_draft_attachment(
    state: State<'_, AppState>,
    draft_id: String,
    name: String,
    content_type: String,
    data_base64: String,
) -> Res<DraftAttachment> {
    state.service.add_draft_attachment(&draft_id, &name, &content_type, &data_base64).await
}

/// Attach the files just dropped on the window (where Tauri reports file
/// drops: see `dropped.rs`).
#[tauri::command]
#[specta::specta]
pub async fn attach_dropped_files(
    state: State<'_, AppState>,
    dropped: State<'_, dropped::DroppedFiles>,
    draft_id: String,
) -> Res<dropped::DroppedAttachments> {
    dropped::attach(&state, &dropped, &draft_id).await
}

#[tauri::command]
#[specta::specta]
pub async fn remove_draft_attachment(state: State<'_, AppState>, attachment_id: String) -> Res<()> {
    state.service.remove_draft_attachment(&attachment_id).await
}

/// Copy a message's attached files onto a draft that forwards it.
#[tauri::command]
#[specta::specta]
pub async fn forward_attachments(
    state: State<'_, AppState>,
    message_id: i64,
    draft_id: String,
) -> Res<Vec<DraftAttachment>> {
    state.service.forward_attachments(message_id, &draft_id).await
}

/// The quoted original a reply to this message carries (shown read-only
/// under the reply while composing; it's added when sending).
#[tauri::command]
#[specta::specta]
pub async fn get_reply_quote(state: State<'_, AppState>, message_id: i64) -> Res<String> {
    state.service.reply_quote(message_id).await
}

/// Mark every message in a folder read: the cache now, the server in the
/// background (`mark_read_progress` events).
#[tauri::command]
#[specta::specta]
pub async fn mark_folder_read(state: State<'_, AppState>, account_id: String, folder_id: String) -> Res<()> {
    state.service.mark_folder_read(&account_id, &folder_id).await
}

/// Stop marking a folder read on the server (what's done stays done).
#[tauri::command]
#[specta::specta]
pub fn stop_mark_folder_read(state: State<'_, AppState>, account_id: String, folder_id: String) {
    state.service.stop_mark_folder_read(&account_id, &folder_id);
}

/// Create a folder under `parent_id` (top level when null); returns its id.
#[tauri::command]
#[specta::specta]
pub async fn create_folder(
    state: State<'_, AppState>,
    account_id: String,
    parent_id: Option<String>,
    name: String,
) -> Res<String> {
    state.service.create_folder(&account_id, parent_id.as_deref(), &name).await
}

/// Rename a folder; returns the folders whose ids changed with it (IMAP).
#[tauri::command]
#[specta::specta]
pub async fn rename_folder(
    state: State<'_, AppState>,
    account_id: String,
    folder_id: String,
    name: String,
) -> Res<Vec<FolderIdChange>> {
    state.service.rename_folder(&account_id, &folder_id, &name).await
}

/// Move a folder under `parent_id` (top level when null); returns the
/// folders whose ids changed with it (IMAP).
#[tauri::command]
#[specta::specta]
pub async fn move_folder(
    state: State<'_, AppState>,
    account_id: String,
    folder_id: String,
    parent_id: Option<String>,
) -> Res<Vec<FolderIdChange>> {
    state.service.move_folder(&account_id, &folder_id, parent_id.as_deref()).await
}

/// Delete a folder with its subfolders (into Trash where the account can).
#[tauri::command]
#[specta::specta]
pub async fn delete_folder(state: State<'_, AppState>, account_id: String, folder_id: String) -> Res<()> {
    state.service.delete_folder(&account_id, &folder_id).await
}

/// Every cached message of a conversation (Sent included), newest first.
#[tauri::command]
#[specta::specta]
pub async fn list_conversation(
    state: State<'_, AppState>,
    account_id: String,
    conversation_id: String,
) -> Res<Vec<MessageSummary>> {
    state.service.conversation(&account_id, &conversation_id).await
}

/// Drafts in a conversation saved elsewhere (another device or app), newest first.
#[tauri::command]
#[specta::specta]
pub async fn list_conversation_drafts(
    state: State<'_, AppState>,
    account_id: String,
    conversation_id: String,
) -> Res<Vec<MessageSummary>> {
    state.service.conversation_drafts(&account_id, &conversation_id).await
}

/// Edit a draft saved elsewhere (another device or app) here: returns the
/// local draft that now stands for it.
#[tauri::command]
#[specta::specta]
pub async fn edit_server_draft(state: State<'_, AppState>, message_id: i64) -> Res<Draft> {
    state.service.edit_server_draft(message_id).await
}

/// The search box over cached mail: results, close matches and what matched.
#[tauri::command]
#[specta::specta]
pub async fn search_mail(state: State<'_, AppState>, request: SearchRequest) -> Res<SearchResults> {
    state.service.search_mail(request).await
}

/// Calendar events matching the search box's words (no accounts: all).
#[tauri::command]
#[specta::specta]
pub async fn search_events(state: State<'_, AppState>, account_ids: Vec<String>, text: String, limit: u32) -> Res<Vec<CalendarEvent>> {
    state.service.search_events(&account_ids, &text, limit).await
}

/// People mail was exchanged with, matching the search box's words.
#[tauri::command]
#[specta::specta]
pub async fn search_people(state: State<'_, AppState>, text: String, limit: u32) -> Res<Vec<PersonResult>> {
    state.service.search_people(&text, limit).await
}

/// Search the server as well (Graph), caching new hits.  Returns how many
/// were added, or `null` when the account can't search its server.
#[tauri::command]
#[specta::specta]
pub async fn search_server(state: State<'_, AppState>, account_id: String, text: String) -> Res<Option<u32>> {
    state.service.search_server(&account_id, &text).await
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

/// The message's attached files (not inline images).
#[tauri::command]
#[specta::specta]
pub async fn list_message_attachments(state: State<'_, AppState>, message_id: i64) -> Res<Vec<MessageAttachment>> {
    state.service.message_attachments(message_id).await
}

/// Download an attached file and open it with the default app.
#[tauri::command]
#[specta::specta]
pub async fn open_attachment(app: AppHandle, state: State<'_, AppState>, message_id: i64, attachment_id: String) -> Res<()> {
    let file = state.service.attachment_file(message_id, &attachment_id).await?;
    files::open_with_default_app(&app, message_id, &file.name, &file.data).await
}

/// Download an attached file to the Downloads folder; returns its path.
#[tauri::command]
#[specta::specta]
pub async fn save_attachment(app: AppHandle, state: State<'_, AppState>, message_id: i64, attachment_id: String) -> Res<String> {
    let file = state.service.attachment_file(message_id, &attachment_id).await?;
    let path = files::save_to_downloads(&app, &file.name, &file.data).await?;
    Ok(path.to_string_lossy().into_owned())
}

/// Show a saved file in the file manager.
#[tauri::command]
#[specta::specta]
pub fn show_in_folder(app: AppHandle, path: String) -> Res<()> {
    files::reveal(&app, &path)
}

/// Download up to `limit` messages older than the folder's cached mail
/// (beyond the sync window).  Returns how many were added.
#[tauri::command]
#[specta::specta]
pub async fn load_older_messages(state: State<'_, AppState>, account_id: String, folder_id: String, limit: u32) -> Res<u32> {
    state.service.load_older(&account_id, &folder_id, limit).await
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
    state.service.set_flag(message_id, FlagChange::Completed(completed)).await
}

/// Move to Trash (or delete permanently if already in Trash).  Returns what
/// `undo_delete` needs, or `null` when the delete was permanent.
#[tauri::command]
#[specta::specta]
pub async fn delete_message(state: State<'_, AppState>, message_id: i64) -> Res<Option<DeletedMessage>> {
    state.service.delete_message(message_id).await
}

/// Report as junk or phishing (moves to Junk) or not junk (moves to the
/// Inbox).  Returns what `undo_delete` needs to move it back, or `null` when
/// it didn't move.
#[tauri::command]
#[specta::specta]
pub async fn report_message(state: State<'_, AppState>, message_id: i64, kind: ReportKind) -> Res<Option<DeletedMessage>> {
    state.service.report_message(message_id, kind).await
}

/// Move a deleted message back from Trash.
#[tauri::command]
#[specta::specta]
pub async fn undo_delete(state: State<'_, AppState>, deleted: DeletedMessage) -> Res<()> {
    state.service.undo_delete(deleted).await
}

/// Drop cached bodies and images (they re-download on open).
#[tauri::command]
#[specta::specta]
pub async fn clear_message_cache(state: State<'_, AppState>, account_id: String) -> Res<()> {
    state.service.clear_body_cache(&account_id).await
}

// ── Calendar ─────────────────────────────────────────────────────────────────

/// Every account's calendars.
#[tauri::command]
#[specta::specta]
pub async fn list_calendars(state: State<'_, AppState>) -> Res<Vec<Calendar>> {
    state.service.calendars().await
}

/// Cached events overlapping `[from, to)` (RFC 3339) in every calendar.
#[tauri::command]
#[specta::specta]
pub async fn list_calendar_events(state: State<'_, AppState>, from: String, to: String) -> Res<Vec<CalendarEvent>> {
    state.service.calendar_events(&from, &to).await
}

/// Sync one account's calendars now, or every account's.
#[tauri::command]
#[specta::specta]
pub async fn sync_calendars(state: State<'_, AppState>, account_id: Option<String>) -> Res<()> {
    state.service.sync_calendars(account_id.as_deref()).await
}

/// Calendar sync state of each account that has calendars.
#[tauri::command]
#[specta::specta]
pub async fn get_calendar_statuses(state: State<'_, AppState>) -> Res<Vec<CalendarStatus>> {
    state.service.calendar_statuses().await
}

/// An event's description, and for a series its pattern (from the server).
#[tauri::command]
#[specta::specta]
pub async fn get_event_details(state: State<'_, AppState>, event_id: i64) -> Res<EventDetails> {
    state.service.event_details(event_id).await
}

/// Create an event; returns it (`null` for a series, which arrives through `calendar_changed`).
#[tauri::command]
#[specta::specta]
pub async fn create_event(state: State<'_, AppState>, account_id: String, input: EventInput) -> Res<Option<CalendarEvent>> {
    state.service.create_event(&account_id, input).await
}

/// Change an event, one occurrence, or its whole series.
#[tauri::command]
#[specta::specta]
pub async fn update_event(state: State<'_, AppState>, event_id: i64, input: EventInput, scope: EditScope) -> Res<()> {
    state.service.update_event(event_id, input, scope).await
}

/// Delete an event, one occurrence, this and the following ones, or the
/// series.  A meeting you organise is cancelled with `comment` as the note.
#[tauri::command]
#[specta::specta]
pub async fn delete_event(state: State<'_, AppState>, event_id: i64, scope: EditScope, comment: Option<String>) -> Res<()> {
    state.service.delete_event(event_id, scope, comment).await
}

/// Answer an invitation (this occurrence, or the series).
#[tauri::command]
#[specta::specta]
pub async fn respond_to_event(state: State<'_, AppState>, event_id: i64, rsvp: RsvpInput, scope: EditScope) -> Res<()> {
    state.service.respond_to_event(event_id, rsvp, scope).await
}

/// Answer an invitation that came by email and isn't in your calendar yet.
#[tauri::command]
#[specta::specta]
pub async fn respond_to_invite(state: State<'_, AppState>, message_id: i64, rsvp: RsvpInput) -> Res<()> {
    state.service.respond_to_invite(message_id, rsvp).await
}

/// Busy times of people in `[start, end)` (scheduling assistant).
#[tauri::command]
#[specta::specta]
pub async fn get_free_busy(
    state: State<'_, AppState>,
    account_id: String,
    addresses: Vec<String>,
    start: String,
    end: String,
) -> Res<Vec<FreeBusy>> {
    state.service.free_busy(&account_id, addresses, &start, &end).await
}

/// People to invite matching `query`.
#[tauri::command]
#[specta::specta]
pub async fn suggest_people(state: State<'_, AppState>, account_id: String, query: String) -> Res<Vec<EventPerson>> {
    state.service.suggest_people(&account_id, &query).await
}

/// What a meeting email is about (`null` for other mail).  Meeting details
/// in its text are read from the cached body: ask once it has loaded.
#[tauri::command]
#[specta::specta]
pub async fn get_meeting_invite(state: State<'_, AppState>, message_id: i64) -> Res<Option<MeetingInvite>> {
    state.service.meeting_invite(message_id).await
}

/// A new event made from an email, for the editor (Add to calendar).
/// `calendar_id` is empty, and `start` / `end` too when the email gives no time.
#[tauri::command]
#[specta::specta]
pub async fn event_from_message(state: State<'_, AppState>, message_id: i64) -> Res<EventInput> {
    state.service.event_from_message(message_id).await
}

/// The events in a calendar file's text (`.ics`), to import.
#[tauri::command]
#[specta::specta]
pub async fn read_calendar_file(state: State<'_, AppState>, ics: String) -> Res<Vec<EventInput>> {
    state.service.read_calendar_file(&ics)
}

/// The events in a calendar file attached to an email, to import.
#[tauri::command]
#[specta::specta]
pub async fn read_attachment_calendar(state: State<'_, AppState>, message_id: i64, attachment_id: String) -> Res<Vec<EventInput>> {
    state.service.attachment_calendar(message_id, &attachment_id).await
}

/// Add events from a calendar file to a calendar (ones already there are skipped).
#[tauri::command]
#[specta::specta]
pub async fn import_events(
    state: State<'_, AppState>,
    account_id: String,
    calendar_id: String,
    events: Vec<EventInput>,
) -> Res<ImportResult> {
    state.service.import_events(&account_id, &calendar_id, events).await
}

#[tauri::command]
#[specta::specta]
pub async fn snooze_reminder(state: State<'_, AppState>, event_id: i64, minutes: u32) -> Res<()> {
    state.service.snooze_reminder(event_id, minutes).await
}

#[tauri::command]
#[specta::specta]
pub async fn dismiss_reminder(state: State<'_, AppState>, event_id: i64) -> Res<()> {
    state.service.dismiss_reminder(event_id).await
}

#[tauri::command]
#[specta::specta]
pub async fn create_calendar(state: State<'_, AppState>, account_id: String, name: String) -> Res<Calendar> {
    state.service.create_calendar(&account_id, &name).await
}

#[tauri::command]
#[specta::specta]
pub async fn rename_calendar(state: State<'_, AppState>, account_id: String, calendar_id: String, name: String) -> Res<()> {
    state.service.rename_calendar(&account_id, &calendar_id, &name).await
}

#[tauri::command]
#[specta::specta]
pub async fn delete_calendar(state: State<'_, AppState>, account_id: String, calendar_id: String) -> Res<()> {
    state.service.delete_calendar(&account_id, &calendar_id).await
}

// ── Drafts and sending ───────────────────────────────────────────────────────

#[tauri::command]
#[specta::specta]
pub async fn load_drafts(state: State<'_, AppState>, account_id: String) -> Res<Vec<Draft>> {
    state.service.drafts(&account_id).await
}

#[tauri::command]
#[specta::specta]
pub async fn save_draft(state: State<'_, AppState>, draft: DraftInput, upload: bool) -> Res<bool> {
    state.service.save_draft(draft, upload).await
}

/// Close a draft with Save (it leaves the draft bar), or open it again.
#[tauri::command]
#[specta::specta]
pub async fn set_draft_closed(state: State<'_, AppState>, id: String, closed: bool) -> Res<()> {
    state.service.set_draft_closed(&id, closed).await
}

#[tauri::command]
#[specta::specta]
pub async fn delete_draft(state: State<'_, AppState>, account_id: String, id: String) -> Res<()> {
    state.service.delete_draft(&account_id, &id).await
}

/// Delete a draft, its server copy to Trash (Deleted Items); see `restore_draft`.
#[tauri::command]
#[specta::specta]
pub async fn trash_draft(state: State<'_, AppState>, account_id: String, id: String) -> Res<TrashedDraft> {
    state.service.trash_draft(&account_id, &id).await
}

/// Undo `trash_draft`: the draft as it was, its server copy back in Drafts.
#[tauri::command]
#[specta::specta]
pub async fn restore_draft(state: State<'_, AppState>, draft: DraftInput, trashed: TrashedDraft) -> Res<Draft> {
    state.service.restore_draft(draft, trashed).await
}

/// Queue a message in the outbox (it goes at `message.send_at`).
#[tauri::command]
#[specta::specta]
pub async fn send_message(state: State<'_, AppState>, message: OutgoingInput) -> Res<OutboxItem> {
    state.service.send(message).await
}

/// Take back a queued message; `false` when it's already being sent.
#[tauri::command]
#[specta::specta]
pub async fn cancel_send(state: State<'_, AppState>, id: String) -> Res<bool> {
    state.service.cancel_send(&id).await
}

/// Send a queued message at another time (now: send it now); `null` when
/// it's too late to change.
#[tauri::command]
#[specta::specta]
pub async fn reschedule_send(state: State<'_, AppState>, id: String, send_at: String) -> Res<Option<OutboxItem>> {
    state.service.reschedule_send(&id, &send_at).await
}

/// Messages waiting in the outbox or being sent.
#[tauri::command]
#[specta::specta]
pub async fn list_outbox(state: State<'_, AppState>) -> Res<Vec<OutboxItem>> {
    state.service.outbox().await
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

/// The account's tags as the server defines them (Outlook categories), with
/// colours.  Empty for providers without server-side tags.
#[tauri::command]
#[specta::specta]
pub async fn list_tag_definitions(state: State<'_, AppState>, account_id: String) -> Res<Vec<TagDefinition>> {
    state.service.tag_definitions(&account_id).await
}

/// Add a tag to the account's server-side tag list (best effort).
#[tauri::command]
#[specta::specta]
pub async fn create_tag_definition(state: State<'_, AppState>, account_id: String, tag: TagDefinition) -> Res<()> {
    state.service.create_tag_definition(&account_id, tag).await
}

/// Change a tag's colour (Outlook: the category's colour, for every app).
#[tauri::command]
#[specta::specta]
pub async fn update_tag_definition(state: State<'_, AppState>, account_id: String, tag: TagDefinition) -> Res<()> {
    state.service.update_tag_definition(&account_id, tag).await
}

/// Open an http(s) link in the default browser (e.g. "create an app password").
#[tauri::command]
#[specta::specta]
pub async fn open_link(app: AppHandle, url: String) -> Res<()> {
    use tauri_plugin_opener::OpenerExt;
    if !(url.starts_with("https://") || url.starts_with("http://")) {
        return Err(ApiError::invalid("Only web links can be opened"));
    }
    app.opener()
        .open_url(&url, None::<&str>)
        .map_err(|e| ApiError::new(tokushi_core::ErrorKind::Other, format!("Couldn't open the browser: {e}")))
}

// ── Translation ──────────────────────────────────────────────────────────────

/// The language `text` is written in (`fr`, `zh-Hant`), when it's clear.
#[tauri::command]
#[specta::specta]
pub async fn detect_language(text: String) -> Option<String> {
    tokushi_translate::detect(&text)
}

/// The engine and models to translate `from` → `to`, downloaded from
/// Mozilla the first time (progress: `translation_download` events).  The
/// webview reads the files through the `tokushi-translations` scheme.
#[tauri::command]
#[specta::specta]
pub async fn prepare_translation(app: AppHandle, state: State<'_, AppState>, from: String, to: String) -> Res<TranslationFiles> {
    let events = events::TauriEvents(app);
    let progress = move |done, total| events.emit(CoreEvent::TranslationDownload { done, total });
    state.translations.prepare(&from, &to, &progress).await
}

/// Languages whose models are downloaded, and their size.
#[tauri::command]
#[specta::specta]
pub async fn list_translation_languages(state: State<'_, AppState>) -> Res<Vec<DownloadedLanguage>> {
    state.translations.downloaded().await
}

/// Delete a language's models, or (no language) everything downloaded for translation.
#[tauri::command]
#[specta::specta]
pub async fn delete_translation_language(state: State<'_, AppState>, language: Option<String>) -> Res<()> {
    state.translations.delete(language.as_deref()).await
}

// ── Spelling ─────────────────────────────────────────────────────────────────

/// Corrections for a misspelled word, best first (it may have none).
/// `None`: it's spelled right, or there's no dictionary to tell.
#[tauri::command]
#[specta::specta]
pub async fn check_spelling(word: String) -> Option<Vec<String>> {
    spelling::check(word).await
}

/// Add a word to your own dictionary, shared with other apps.
#[tauri::command]
#[specta::specta]
pub async fn add_to_dictionary(word: String) -> Res<()> {
    spelling::add(word).await
}

// ── Window and tray ──────────────────────────────────────────────────────────

/// Whether closing / minimizing the window hides it in the tray (Tokushi
/// keeps running and syncing) instead of quitting / minimizing.
#[tauri::command]
#[specta::specta]
pub fn set_window_behavior(behavior: State<'_, tray::WindowBehavior>, close_to_tray: bool, minimize_to_tray: bool) {
    behavior.set(close_to_tray, minimize_to_tray);
}

/// What the desktop supports (tray icon; being told about minimizing).
#[tauri::command]
#[specta::specta]
pub fn window_support(app: AppHandle) -> tray::WindowSupport {
    tray::support(&app)
}

/// Match the native title bar to Tokushi's light / dark mode (`None`: follow
/// the system).  Windows only: on Linux, tao would set GTK's dark preference
/// for the whole app, which WebKitGTK then reports as the system's
/// `prefers-color-scheme` (what the System mode follows).
#[tauri::command]
#[specta::specta]
pub fn set_window_theme(app: AppHandle, dark: Option<bool>) {
    #[cfg(windows)]
    {
        use tauri::Manager;
        if let Some(w) = app.get_webview_window("main") {
            let theme = dark.map(|d| if d { tauri::Theme::Dark } else { tauri::Theme::Light });
            if let Err(e) = w.set_theme(theme) {
                tracing::warn!(error = %e, "couldn't set the title bar theme");
            }
        }
    }
    #[cfg(not(windows))]
    let _ = (app, dark);
}

/// Scale the whole interface (Settings → Appearance → UI size), text,
/// icons and spacing alike: `1.0` is normal size.  WebKitGTK multiplies it
/// with the system's display scale and Large Text (font DPI) on its own.
#[tauri::command]
#[specta::specta]
pub fn set_ui_scale(app: AppHandle, scale: f64) {
    use tauri::Manager;
    let scale = if scale.is_finite() { scale.clamp(0.5, 2.0) } else { 1.0 };
    if let Some(w) = app.get_webview_window("main") {
        if let Err(e) = w.set_zoom(scale) {
            tracing::warn!(error = %e, "couldn't set the interface size");
        }
    }
}

/// Show the print dialog for an email's print document.  False: the page
/// prints it itself, from a frame (see `print.rs`).
#[tauri::command]
#[specta::specta]
pub fn print_document(window: tauri::WebviewWindow, html: String) -> Result<bool, ApiError> {
    print::print(&window, html).map_err(|e| ApiError::invalid(e.to_string()))
}

/// Unread Inbox mail in the accounts that notify, and when the tray icon
/// has a dot for it.  The count shows in the tooltip (not with `Off`).
#[tauri::command]
#[specta::specta]
pub fn set_tray_unread(app: AppHandle, count: u32, dot: tray::TrayDot) {
    tray::set_unread(&app, count, dot);
}

/// Quit, even when closing the window would only hide it.
#[tauri::command]
#[specta::specta]
pub fn quit_app(app: AppHandle) {
    app.exit(0);
}
