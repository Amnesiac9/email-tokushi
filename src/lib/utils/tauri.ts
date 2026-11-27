import { invoke } from '@tauri-apps/api/core';

export interface Account {
  id: string;
  email: string;
  display_name: string;
}

export interface Folder {
  name: string;
  delimiter: string | null;
  special_use: string | null;
}

export interface MessageMeta {
  uid: number;
  subject: string;
  from_name: string;
  from_address: string;
  date: string;
  is_read: boolean;
  has_attachments: boolean;
  preview: string;
  /** IMAP `\Flagged` — mirrors Outlook "Flag for follow-up". */
  is_flagged: boolean;
  /** IMAP `$Pinned` keyword — mirrors Outlook pinned messages (Exchange Online). */
  is_pinned: boolean;
  /** IMAP `$FollowUpComplete` keyword — mirrors Outlook "Mark as Complete" (Exchange Online). */
  is_completed: boolean;
  /** RFC 2822 Message-ID header value — used for Microsoft Graph API lookups. */
  internet_message_id: string | null;
}

export interface MessageBody {
  html: string | null;
  text: string | null;
}

export const startOAuth            = ()                   => invoke<Account>('start_oauth');
export const listAccounts          = ()                   => invoke<Account[]>('list_accounts');
export const removeAccount         = (accountId: string)  => invoke<void>('remove_account', { accountId });
/** Re-run OAuth consent for an existing account to grant Microsoft Graph scopes.
 *  Opens a browser tab; resolves when the user completes consent and the new
 *  tokens are stored.  Rejects on timeout or user cancel. */
export const requestGraphConsent   = (accountId: string)  => invoke<void>('request_graph_consent', { accountId });
export const getFolders       = (accountId: string)                                                    => invoke<Folder[]>('get_folders', { accountId });
export const getMessages      = (accountId: string, folder: string, offset: number, limit: number)    => invoke<MessageMeta[]>('get_messages', { accountId, folder, offset, limit });
/** Returns the locally-cached message list without connecting to IMAP. */
export const getMessagesCached = (accountId: string, folder: string, offset: number, limit: number)  => invoke<MessageMeta[]>('get_messages_cached', { accountId, folder, offset, limit });
export const getMessageBody   = (accountId: string, uid: number, folder: string)                      => invoke<MessageBody>('get_message_body', { accountId, uid, folder });
/** Returns a map of content-id → data-URI for all inline images in the message. Fast DB read. */
export const getMessageImages = (accountId: string, uid: number, folder: string)                      => invoke<Record<string, string>>('get_message_images', { accountId, uid, folder });

// ── Reply / SMTP ──────────────────────────────────────────────────────────────

export interface SendReplyParams {
  accountId:   string;
  toAddress:   string;
  subject:     string;
  /** Rich HTML body; `null` sends plain text only. */
  bodyHtml:    string | null;
  /** Plain-text fallback — always required. */
  bodyText:    string;
  /** Original message's Message-ID for threading; `null` if unavailable. */
  inReplyTo:   string | null;
  /** Local draft ID to delete from DB after a successful send. */
  draftId:     string | null;
}

/** Send a reply email via SMTP. Returns the outbox row ID on success. */
export const sendReply = (p: SendReplyParams) =>
  invoke<string>('send_reply', {
    accountId:  p.accountId,
    toAddress:  p.toAddress,
    subject:    p.subject,
    bodyHtml:   p.bodyHtml,
    bodyText:   p.bodyText,
    inReplyTo:  p.inReplyTo,
    draftId:    p.draftId,
  });

// ── Drafts ────────────────────────────────────────────────────────────────────

export interface DraftRow {
  id:              string;
  account_id:      string;
  reply_to_uid:    number | null;
  folder_name:     string | null;
  to_address:      string;
  subject:         string;
  body_html:       string | null;
  body_text:       string;
  in_reply_to:     string | null;
  is_html_capable: boolean;
  created_at:      string;
  updated_at:      string;
}

export interface SaveDraftParams {
  id:            string;
  accountId:     string;
  replyToUid:    number | null;
  folderName:    string | null;
  toAddress:     string;
  subject:       string;
  bodyHtml:      string | null;
  bodyText:      string;
  inReplyTo:     string | null;
  isHtmlCapable: boolean;
}

export const saveDraft   = (p: SaveDraftParams) =>
  invoke<void>('save_draft', {
    id:            p.id,
    accountId:     p.accountId,
    replyToUid:    p.replyToUid,
    folderName:    p.folderName,
    toAddress:     p.toAddress,
    subject:       p.subject,
    bodyHtml:      p.bodyHtml,
    bodyText:      p.bodyText,
    inReplyTo:     p.inReplyTo,
    isHtmlCapable: p.isHtmlCapable,
  });

export const deleteDraft = (accountId: string, id: string) =>
  invoke<void>('delete_draft', { accountId, id });

export const loadDrafts  = (accountId: string) =>
  invoke<DraftRow[]>('load_drafts', { accountId });

// ── Message flags (IMAP write-back) ──────────────────────────────────────────

/** Set or unset the IMAP `\Seen` flag (read / unread). */
export const setMessageRead = (
  accountId: string, folder: string, uid: number, read: boolean,
) => invoke<void>('set_message_read', { accountId, folder, uid, read });

/** Set or unset the IMAP `\Flagged` flag (Outlook "Flag for follow-up"). */
export const setMessageFlagged = (
  accountId: string, folder: string, uid: number, flagged: boolean,
) => invoke<void>('set_message_flagged', { accountId, folder, uid, flagged });

/** Set or unset the `$Pinned` IMAP keyword (Outlook / Exchange Online). */
export const setMessagePinned = (
  accountId: string, folder: string, uid: number, pinned: boolean,
) => invoke<void>('set_message_pinned', { accountId, folder, uid, pinned });

/**
 * Mark or unmark a message as follow-up complete via Exchange Online's
 * `$FollowUpComplete` IMAP keyword (Outlook "Mark as Complete").
 * When completing, the backend also removes `\Flagged` in one atomic call.
 */
export const setMessageCompleted = (
  accountId: string, folder: string, uid: number, completed: boolean,
) => invoke<void>('set_message_completed', { accountId, folder, uid, completed });

// ── Sync ──────────────────────────────────────────────────────────────────────

export interface SyncSettings {
  account_id:    string;
  sync_lookback: string;  // '1_month' | '3_months' | '6_months' | '1_year' | 'all'
  sync_mode:     string;  // 'instant' | '10_min' | '30_min' | '1_hour' | '1_day'
}

export interface SyncStatusPayload {
  account_id:     string;
  status:         'idle' | 'syncing' | 'error';
  folder:         string | null;
  last_synced_at: string | null;
  error:          string | null;
}

export const getSyncSettings = (accountId: string) =>
  invoke<SyncSettings>('get_sync_settings_cmd', { accountId });

export const updateSyncSettings = (accountId: string, lookback: string, mode: string) =>
  invoke<void>('update_sync_settings', { accountId, lookback, mode });

export const triggerSync = (accountId: string) =>
  invoke<void>('trigger_sync', { accountId });

export const getSyncStatus = (accountId: string) =>
  invoke<SyncStatusPayload>('get_sync_status', { accountId });

// ── Preferences & local tags (SQLite-backed) ─────────────────────────────────

export interface MessageTagsRow {
  account_id:  string;
  folder_name: string;
  uid:         number;
  /** In the order applied; last = most recent. */
  tags:        string[];
}

export const getAllPrefs = () =>
  invoke<Record<string, unknown>>('get_all_prefs');

export const setPref = (key: string, value: unknown) =>
  invoke<void>('set_pref', { key, value });

export const listMessageTags = () =>
  invoke<MessageTagsRow[]>('list_message_tags');

export const setMessageTags = (accountId: string, folder: string, uid: number, tags: string[]) =>
  invoke<void>('set_message_tags', { accountId, folder, uid, tags });

// ── Cache management ──────────────────────────────────────────────────────────

/**
 * Wipe all cached message bodies, previews, and inline images for an account.
 * Message metadata (subject, sender, date, read state) is preserved.
 * The next body open will re-fetch and re-parse from IMAP.
 */
export const clearMessageCache = (accountId: string) =>
  invoke<void>('clear_message_cache', { accountId });
