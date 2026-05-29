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
}

export interface MessageBody {
  html: string | null;
  text: string | null;
}

export const startOAuth       = ()                                                                     => invoke<Account>('start_oauth');
export const listAccounts     = ()                                                                     => invoke<Account[]>('list_accounts');
export const removeAccount    = (accountId: string)                                                    => invoke<void>('remove_account', { accountId });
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
  });
