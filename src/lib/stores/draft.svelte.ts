import {
  api, errorMessage,
  type Draft as DraftRow, type DraftAttachment, type DraftInput, type MessageSummary, type OutgoingInput,
} from '$lib/api';
import { settingsStore } from '$lib/stores/settings.svelte';
import { outboxStore, sendProblem, type Outgoing } from '$lib/stores/outbox.svelte';
import { accountStore } from '$lib/stores/accounts.svelte';
import { messageStore } from '$lib/stores/messages.svelte';
import { undoStore } from '$lib/stores/undo.svelte';
import { normalizeEmailColors } from '$lib/emailColors';
import { formatAddress, replyAllRecipients } from '$lib/addresses';
import { asEditorHtml } from '$lib/components/compose/editorExtensions';

// ── Types ─────────────────────────────────────────────────────────────────────

/** What a draft is: a new email, a reply, or a forward. */
export type DraftKind = 'new' | 'reply' | 'forward';

export interface Draft {
  id:                    string;
  accountId:             string;
  kind:                  DraftKind;
  /** Local id of the message this replies to or forwards (null = new email). */
  replyToId:             number | null;
  /** Folder of the message this replies to. */
  folderId:              string | null;
  toAddress:             string;
  ccAddress:             string;
  bccAddress:            string;
  /** Files sent with it (their data stays in the backend). */
  attachments:           DraftAttachment[];
  /** Files being read / uploaded to the backend. */
  attaching?:            number;
  subject:               string;
  bodyHtml:              string;
  bodyText:              string;
  inReplyTo:             string | null;
  isHtmlCapable:         boolean;
  plainTextWarningShown: boolean;
  savedAt:               number | null;  // unix ms
  isDirty:               boolean;
  /** A save is running. */
  saving?:               boolean;
  /** The last save reached only this computer (not the server's Drafts folder). */
  savedLocally?:         boolean;
  /** Closed with Save: out of the draft bar until it's opened again. */
  closed:                boolean;
  /** Bumped when the body is replaced programmatically (editor remounts). */
  editorRevision?:       number;
  /** Why it couldn't be sent (shown in the compose pane). */
  sendError?:            string | null;
  sendErrorDetail?:      string | null;
}

// ── HTML pre-processing for outbound email ────────────────────────────────────

/**
 * Massage TipTap HTML into Outlook-safe email HTML:
 *  1. Zero out <p> margins inline — Outlook's Word rendering engine adds its
 *     own paragraph spacing on top of whatever CSS margins exist, causing
 *     double-spacing between signature lines.
 *  2. Wrap body content in a div with a concrete font-family fallback.
 *     TipTap only inlines font-family when the user explicitly picks one;
 *     otherwise paragraphs inherit the editor's CSS variable (var(--font-sans))
 *     which email clients don't understand, so Outlook falls back to Calibri.
 */
function prepareHtmlForSending(html: string): string {
  const doc = new DOMParser().parseFromString(html, 'text/html');

  // Reset paragraph spacing so Outlook doesn't double-space signature lines.
  // Also replace blank paragraphs (<p><br></p> / <p></p>) with &nbsp; —
  // Outlook's Word engine collapses them to zero height when margin is 0,
  // but a non-breaking space forces the line box to retain its line-height.
  doc.querySelectorAll('p').forEach(p => {
    // Side by side, so an indent (margin-left) stays.
    for (const side of ['marginTop', 'marginRight', 'marginBottom', 'marginLeft'] as const) {
      if (!p.style[side]) p.style[side] = '0';
    }
    if (!p.style.padding) p.style.padding = '0';
    const isEmpty = p.childNodes.length === 0;
    const onlyBr  = p.childNodes.length === 1 && p.firstChild!.nodeName === 'BR';
    if (isEmpty || onlyBr) p.innerHTML = '&nbsp;';
  });

  // A line break ending a paragraph (Shift+Enter, then nothing) shows as an
  // empty line in the editor, but mail clients don't draw a trailing <br>:
  // a non-breaking space after it keeps the line.
  doc.querySelectorAll('br').forEach(br => {
    if (endsBlock(br)) br.after('\u00a0');
  });

  // Wrap content in a div with the app's default font stack. Reading the CSS
  // variable means the fallback matches what the user sees in the editor.
  // Any element-level font-family set by the user still overrides this.
  const fontSans = getComputedStyle(document.documentElement)
    .getPropertyValue('--font-sans').trim() || 'Arial, sans-serif';
  const wrapper = doc.createElement('div');
  wrapper.style.cssText = `font-family: ${fontSans}; font-size: 14px; line-height: 1.4;`;
  while (doc.body.firstChild) wrapper.appendChild(doc.body.firstChild);
  doc.body.appendChild(wrapper);

  // Colours that read for light- and dark-mode recipients alike.
  return normalizeEmailColors(doc.body.innerHTML);
}

/** Pause in typing before a draft is saved (here and to the server). */
const SAVE_DELAY_MS = 2000;
/** Longest a change waits to be saved while typing doesn't pause. */
const SAVE_MAX_WAIT_MS = 15_000;
/** "Saving…" shows at least this long, so a quick save is still seen. */
const SAVING_SHOWN_MS = 500;

const BLOCKS = new Set(['P', 'DIV', 'LI', 'BLOCKQUOTE', 'PRE', 'TD', 'TH', 'H1', 'H2', 'H3', 'H4', 'H5', 'H6', 'BODY']);

/** Nothing visible follows `node` before the end of its block. */
function endsBlock(node: Node): boolean {
  for (let n: Node = node; ; n = n.parentNode!) {
    for (let s = n.nextSibling; s; s = s.nextSibling) {
      if (s.nodeType !== Node.TEXT_NODE || /[^ \t\r\n]/.test(s.textContent ?? '')) return false;
    }
    const parent = n.parentElement;
    if (!parent || BLOCKS.has(parent.tagName)) return true;
  }
}

/** Plain text (e.g. a mailto: body) as editor paragraphs. */
function textToHtml(text: string): string {
  const esc = (t: string) => t.replace(/&/g, '&amp;').replace(/</g, '&lt;').replace(/>/g, '&gt;');
  return text.split(/\r?\n/).map(line => `<p>${esc(line)}</p>`).join('');
}

/** A saved draft as the store holds it. */
/**
 * A saved draft's kind.  One continued from elsewhere answers a message
 * (`in_reply_to`) without one to place it under: its subject tells a
 * forward from a reply.
 */
function kindOf(r: DraftRow): DraftKind {
  if (r.reply_to_id !== null) return r.in_reply_to ? 'reply' : 'forward';
  if (!r.in_reply_to) return 'new';
  return /^\s*(fw|fwd)\s*:/i.test(r.subject) ? 'forward' : 'reply';
}

function fromRow(r: DraftRow): Draft {
  return {
    id:                    r.id,
    accountId:             r.account_id,
    kind:                  kindOf(r),
    replyToId:             r.reply_to_id ?? null,
    folderId:              r.folder_id ?? null,
    toAddress:             r.to_address,
    ccAddress:             r.cc_address,
    bccAddress:            r.bcc_address,
    attachments:           r.attachments,
    subject:               r.subject,
    // Quotes kept in the body (forwards, other apps' replies) carry colours
    // written for white, unreadable in a dark editor: drop the neutral ones
    // (sending drops them anyway).
    bodyHtml:              normalizeEmailColors(r.body_html ?? ''),
    bodyText:              r.body_text,
    inReplyTo:             r.in_reply_to ?? null,
    isHtmlCapable:         r.is_html_capable,
    plainTextWarningShown: false,
    savedAt:               savedTime(r.updated_at),
    isDirty:               false,
    closed:                r.closed,
  };
}

/** When a saved draft was last saved (SQLite's UTC `YYYY-MM-DD HH:MM:SS`), in ms. */
function savedTime(at: string): number {
  const ms = Date.parse(/[zZ]|[+-]\d\d:?\d\d$/.test(at) ? at : `${at.replace(' ', 'T')}Z`);
  return Number.isNaN(ms) ? Date.now() : ms;
}

/** What the backend saves for a draft. */
function draftInput(draft: Draft): DraftInput {
  return {
    id:              draft.id,
    account_id:      draft.accountId,
    reply_to_id:     draft.replyToId,
    folder_id:       draft.folderId,
    to_address:      draft.toAddress,
    cc_address:      draft.ccAddress,
    bcc_address:     draft.bccAddress,
    subject:         draft.subject,
    body_html:       draft.bodyHtml || null,
    body_text:       draft.bodyText,
    in_reply_to:     draft.inReplyTo,
    is_html_capable: draft.isHtmlCapable,
  };
}

/** A file's contents as base64 (no `data:` prefix). */
function readBase64(file: File): Promise<string> {
  return new Promise((resolve, reject) => {
    const reader = new FileReader();
    reader.onload = () => resolve(String(reader.result).replace(/^data:[^,]*,/, ''));
    reader.onerror = () => reject(reader.error ?? new Error('read failed'));
    reader.readAsDataURL(file);
  });
}

// ── Store ─────────────────────────────────────────────────────────────────────

class DraftStore {
  // ── State ──────────────────────────────────────────────────────────────────
  drafts       = $state<Draft[]>([]);
  activeDraftId = $state<string | null>(null);

  // Compose pane geometry
  composeHeight    = $state(280);
  composeFullscreen = $state(false);

  // Close-dialog (save / discard prompt)
  showCloseDialog  = $state(false);
  pendingCloseId   = $state<string | null>(null);

  /** A problem that isn't a failed send (e.g. a file that couldn't be attached). */
  notice          = $state<string | null>(null);

  constructor() {
    outboxStore.onReturn(o => this.takeBack(o));
  }

  // ── Derived ────────────────────────────────────────────────────────────────
  activeDraft = $derived(
    this.activeDraftId
      ? (this.drafts.find(d => d.id === this.activeDraftId) ?? null)
      : null
  );

  composeOpen = $derived(this.activeDraftId !== null);

  /** The drafts in the draft bar: all but those closed with Save. */
  trayDrafts = $derived(this.drafts.filter(d => !d.closed));

  // ── Auto-save (keyed by draft id) ─────────────────────────────────────────
  // A change is saved, here and to the server's Drafts folder, once typing
  // pauses (or after SAVE_MAX_WAIT_MS of steady typing), and on close.  One
  // save runs at a time per draft; asks meanwhile become one save after it.
  private pauseTimers = new Map<string, ReturnType<typeof setTimeout>>();
  private maxTimers   = new Map<string, ReturnType<typeof setTimeout>>();
  /** Changes per draft, so a save only clears what it actually saved. */
  private revisions = new Map<string, number>();
  /** The save running per draft, and the one queued after it. */
  private running = new Map<string, Promise<void>>();
  private queued  = new Map<string, Promise<void>>();

  // ── Initialisation ────────────────────────────────────────────────────────

  /**
   * Load persisted drafts for an account on app start / account switch.
   * Replaces the current draft list; does not open any compose pane.
   */
  async loadForAccount(accountId: string) {
    try {
      const rows: DraftRow[] = await api.loadDrafts(accountId);
      // Replace any existing drafts for this account with the persisted set.
      const otherAccountDrafts = this.drafts.filter(d => d.accountId !== accountId);
      this.drafts = [...otherAccountDrafts, ...rows.map(fromRow)];
    } catch (e) {
      console.error('[draftStore] loadForAccount failed:', e);
    }
  }

  /**
   * Drop drafts the backend no longer has: sent or deleted in another app
   * (it notices when their server copy leaves Drafts).  Drafts with changes
   * not yet saved, or open, stay.
   */
  async refreshForAccount(accountId: string) {
    let rows: DraftRow[];
    try {
      rows = await api.loadDrafts(accountId);
    } catch (e) {
      console.error('[draftStore] refresh failed:', e);
      return;
    }
    const kept = new Set(rows.map(r => r.id));
    const gone = this.drafts.filter(d =>
      d.accountId === accountId && !kept.has(d.id) && d.id !== this.activeDraftId
      && d.savedAt !== null && !d.isDirty && !d.saving && !this.running.has(d.id));
    if (gone.length) this.drafts = this.drafts.filter(d => !gone.includes(d));
  }

  /**
   * Your drafts answering any of `messages` (a conversation), newest first:
   * replies and forwards written here, and drafts continued from elsewhere
   * that answer one of them.
   */
  draftsIn(messages: MessageSummary[]): Draft[] {
    if (messages.length === 0) return [];
    const account = messages[0].account_id;
    const ids = new Set(messages.map(m => m.id));
    const messageIds = new Set(messages.map(m => m.internet_message_id).filter(Boolean));
    return this.drafts
      .filter(d => d.accountId === account
        && ((d.replyToId !== null && ids.has(d.replyToId)) || (!!d.inReplyTo && messageIds.has(d.inReplyTo))))
      .sort((a, b) => (b.savedAt ?? Date.now()) - (a.savedAt ?? Date.now()));
  }

  // ── Open / restore ────────────────────────────────────────────────────────

  /** The account's signature for this kind of draft ('' if it has none or it isn't used here). */
  signatureFor(accountId: string, kind: DraftKind): string {
    const s = settingsStore.getAccountSettings(accountId);
    if (!s.signature) return '';
    return s.signatureMode === 'all' || (s.signatureMode === 'new' && kind === 'new') ? s.signature : '';
  }

  /** Body a draft starts with: a line to write on, a blank line, then the signature. */
  private startBody(accountId: string, kind: DraftKind): string {
    const sig = this.signatureFor(accountId, kind);
    return sig ? `<p></p><p></p>${sig}` : '';
  }

  /**
   * Send a draft from another account, keeping what's been written.  The
   * old account's signature (where it was left untouched) becomes the new
   * one's.  The old account's server copy is deleted on the next save.
   */
  changeAccount(id: string, accountId: string) {
    const draft = this.drafts.find(d => d.id === id);
    if (!draft || draft.accountId === accountId) return;
    const oldSig = asEditorHtml(this.signatureFor(draft.accountId, draft.kind));
    const newSig = asEditorHtml(this.signatureFor(accountId, draft.kind));
    const body = draft.bodyHtml;
    let next = body;
    if (oldSig && body.endsWith(oldSig)) next = body.slice(0, body.length - oldSig.length) + newSig;
    else if (oldSig && body.includes(oldSig)) next = body.replace(oldSig, newSig);
    else if (!oldSig && newSig) next = `${body}<p></p>${newSig}`;
    draft.accountId = accountId;
    if (next !== body) {
      draft.bodyHtml = next;
      draft.editorRevision = (draft.editorRevision ?? 0) + 1;
    }
    draft.isDirty = true;
    this.scheduleAutoSave(id);
  }

  /** Open a new email (optionally filled in, e.g. from a mailto: link). */
  openNew(accountId: string, prefill?: { to?: string; cc?: string; bcc?: string; subject?: string; body?: string }) {
    const id = crypto.randomUUID();
    const useHtml = settingsStore.general.defaultFormat === 'html';
    const draft: Draft = {
      id,
      accountId,
      kind:                  'new',
      replyToId:             null,
      folderId:              null,
      toAddress:             prefill?.to ?? '',
      ccAddress:             prefill?.cc ?? '',
      bccAddress:            prefill?.bcc ?? '',
      attachments:           [],
      subject:               prefill?.subject ?? '',
      bodyHtml:              (prefill?.body ? textToHtml(prefill.body) : '') + this.startBody(accountId, 'new'),
      bodyText:              '',
      inReplyTo:             null,
      isHtmlCapable:         useHtml,
      plainTextWarningShown: false,
      savedAt:               null,
      isDirty:               false,
      closed:                false,
    };
    this.drafts.push(draft);
    this.activeDraftId    = id;
    this.composeFullscreen = false;
  }

  /** The address of the account a reply goes out from (left out of reply-all, as Outlook does). */
  private accountAddress(accountId: string): string {
    return accountStore.accounts.find(a => a.id === accountId)?.email ?? '';
  }

  /**
   * Open a reply (to the sender, or with `all` to everyone).  An existing
   * reply draft for the message is reopened instead.
   */
  openReply(accountId: string, msg: MessageSummary, isHtmlCapable: boolean, all = false) {
    const existing = this.drafts.find(d => d.replyToId === msg.id && d.kind === 'reply');
    if (existing) {
      this.activate(existing);
      this.composeFullscreen = settingsStore.general.replyFullPane;
      return;
    }

    const sender = { name: msg.from_name, address: msg.from_address };
    const self = this.accountAddress(accountId);
    const mine = !!self && self.toLowerCase() === msg.from_address.toLowerCase();
    // With the name, so the To field shows who it is.
    let to = formatAddress(sender);
    let cc = '';
    if (all) {
      ({ to, cc } = replyAllRecipients(sender, msg.to_addresses, msg.cc_addresses, [self]));
      // Nobody left (a message to yourself): reply to the sender.
      if (!to && !cc) to = formatAddress(sender);
    } else if (mine && msg.to_addresses) {
      // Replying to a message this account sent: to whoever it went to.
      to = msg.to_addresses;
    }
    const base = msg.subject.replace(/^((re|fw|fwd)\s*:\s*)+/i, '').trim();
    this.open({
      accountId,
      kind:          'reply',
      replyToId:     msg.id,
      folderId:      msg.folder_id,
      toAddress:     to,
      ccAddress:     cc,
      subject:       `Re: ${base}`,
      inReplyTo:     msg.internet_message_id,
      isHtmlCapable: settingsStore.general.replyFormat === 'html' ? true : isHtmlCapable,
    });
  }

  /** Forward a message: its text is quoted under yours and its files come along. */
  openForward(accountId: string, msg: MessageSummary, isHtmlCapable: boolean) {
    const existing = this.drafts.find(d => d.replyToId === msg.id && d.kind === 'forward');
    if (existing) {
      this.activate(existing);
      this.composeFullscreen = settingsStore.general.replyFullPane;
      return;
    }
    const base = msg.subject.replace(/^((re|fw|fwd)\s*:\s*)+/i, '').trim();
    const draft = this.open({
      accountId,
      kind:          'forward',
      replyToId:     msg.id,
      folderId:      msg.folder_id,
      toAddress:     '',
      ccAddress:     '',
      subject:       `Fw: ${base}`,
      inReplyTo:     null,
      isHtmlCapable: settingsStore.general.replyFormat === 'html' ? true : isHtmlCapable,
    });
    if (!msg.has_attachments) return;
    if (settingsStore.general.blockAttachments) {
      this.notice = "The original's files weren't attached: attachments are blocked (Settings → Reading).";
      return;
    }
    draft.attaching = (draft.attaching ?? 0) + 1;
    api.forwardAttachments(msg.id, draft.id)
      .then(files => { draft.attachments.push(...files); })
      .catch(e => { this.notice = `Couldn't attach the original's files: ${errorMessage(e)}`; })
      .finally(() => { draft.attaching = (draft.attaching ?? 1) - 1; });
  }

  private open(fields: Pick<Draft,
    'accountId' | 'kind' | 'replyToId' | 'folderId' | 'toAddress' | 'ccAddress' | 'subject' | 'inReplyTo' | 'isHtmlCapable'
  >): Draft {
    const draft: Draft = {
      ...fields,
      id:                    crypto.randomUUID(),
      bccAddress:            '',
      attachments:           [],
      bodyHtml:              this.startBody(fields.accountId, fields.kind),
      bodyText:              '',
      plainTextWarningShown: false,
      savedAt:               null,
      isDirty:               false,
      closed:                false,
    };
    this.drafts.push(draft);
    this.activeDraftId    = draft.id;
    this.composeFullscreen = settingsStore.general.replyFullPane;
    // `push` stores a reactive copy: hand back that one.
    return this.drafts[this.drafts.length - 1];
  }

  // ── Attachments ───────────────────────────────────────────────────────────

  /** Attach files (read here, stored by the backend with the draft). */
  async attachFiles(id: string, files: File[]) {
    const draft = this.drafts.find(d => d.id === id);
    if (!draft) return;
    draft.attaching = (draft.attaching ?? 0) + files.length;
    for (const file of files) {
      try {
        const data = await readBase64(file);
        const added = await api.addDraftAttachment(draft.id, file.name, file.type, data);
        draft.attachments.push(added);
        draft.isDirty = true;
        this.scheduleAutoSave(id);
      } catch (e) {
        this.notice = `Couldn't attach ${file.name}: ${errorMessage(e)}`;
      } finally {
        draft.attaching = (draft.attaching ?? 1) - 1;
      }
    }
  }

  /** Attach the files just dropped from the file manager (see fileDrop.svelte.ts). */
  async attachDropped(id: string) {
    const draft = this.drafts.find(d => d.id === id);
    if (!draft) return;
    draft.attaching = (draft.attaching ?? 0) + 1;
    try {
      const { added, skipped } = await api.attachDroppedFiles(draft.id);
      if (added.length) {
        draft.attachments.push(...added);
        draft.isDirty = true;
        this.scheduleAutoSave(id);
      }
      if (skipped.length) this.notice = `Couldn't attach ${skipped.join(', ')}`;
    } catch (e) {
      this.notice = `Couldn't attach the dropped files: ${errorMessage(e)}`;
    } finally {
      draft.attaching = (draft.attaching ?? 1) - 1;
    }
  }

  async removeAttachment(id: string, attachmentId: string) {
    const draft = this.drafts.find(d => d.id === id);
    if (!draft) return;
    draft.attachments = draft.attachments.filter(a => a.id !== attachmentId);
    draft.isDirty = true;
    this.scheduleAutoSave(id);
    await api.removeDraftAttachment(attachmentId).catch(e => console.error('[draftStore] remove attachment failed:', e));
  }

  /** Make a backgrounded draft active (opens the compose pane). */
  /**
   * Continue a draft saved elsewhere (another device or app; `msg` is in
   * Drafts) in the editor.  It becomes a local draft whose saves and send
   * update that server copy.
   */
  async editServerDraft(msg: MessageSummary) {
    try {
      const row = await api.editServerDraft(msg.id);
      if (!this.drafts.some(d => d.id === row.id)) this.drafts.push(fromRow(row));
      if (this.activeDraftId && this.activeDraftId !== row.id) await this.backgroundActive();
      this.restoreDraft(row.id);
      // It's no longer a draft from elsewhere.
      if (msg.conversation_id) messageStore.loadThread(msg.account_id, msg.conversation_id);
    } catch (e) {
      undoStore.error = `Couldn't open the draft: ${errorMessage(e)}`;
    }
  }

  restoreDraft(id: string) {
    const draft = this.drafts.find(d => d.id === id);
    if (draft) {
      this.activate(draft);
      // Replies open the way the last one was left (full pane or split).
      this.composeFullscreen = draft.replyToId !== null && settingsStore.general.replyFullPane;
    }
  }

  /** Make a draft the open one: one closed with Save is back in the draft bar. */
  private activate(draft: Draft) {
    this.activeDraftId = draft.id;
    this.setClosed(draft, false);
  }

  /** Close a draft (out of the draft bar) or open it again, across restarts too. */
  private setClosed(draft: Draft, closed: boolean) {
    if (draft.closed === closed) return;
    draft.closed = closed;
    api.setDraftClosed(draft.id, closed).catch(e => console.error('[draftStore] set closed failed:', e));
  }

  /**
   * Collapse the active draft to a tab without showing a dialog.
   * Saves if dirty, then clears the active slot.
   */
  async backgroundActive() {
    const id = this.activeDraftId;
    if (!id) return;
    const draft = this.drafts.find(d => d.id === id);
    if (draft && (draft.isDirty || draft.savedLocally)) {
      this.saveNow(id).catch(e => console.error('[draftStore] backgroundActive save failed:', e));
    }
    this.activeDraftId    = null;
    this.composeFullscreen = false;
  }

  // ── Draft content updates ─────────────────────────────────────────────────

  /** Update mutable fields and schedule an auto-save. */
  updateDraft(
    id: string,
    fields: Partial<Pick<Draft,
      'toAddress' | 'ccAddress' | 'bccAddress' | 'subject' | 'bodyHtml' | 'bodyText' | 'plainTextWarningShown'
    >>,
  ) {
    const draft = this.drafts.find(d => d.id === id);
    if (!draft) return;
    Object.assign(draft, fields);
    if (!('plainTextWarningShown' in fields)) {
      draft.isDirty = true;
      this.scheduleAutoSave(id);
    }
  }

  /** A change: saved once typing pauses, or after a while of steady typing. */
  private scheduleAutoSave(id: string) {
    this.revisions.set(id, (this.revisions.get(id) ?? 0) + 1);

    clearTimeout(this.pauseTimers.get(id));
    this.pauseTimers.set(id, setTimeout(() => this.autoSave(id), SAVE_DELAY_MS));
    if (!this.maxTimers.has(id)) {
      this.maxTimers.set(id, setTimeout(() => this.autoSave(id), SAVE_MAX_WAIT_MS));
    }
  }

  private autoSave(id: string) {
    this.cancelAutoSave(id);
    this.persistDraft(id).catch(e => console.error('[draftStore] auto-save failed:', e));
  }

  private cancelAutoSave(id: string) {
    clearTimeout(this.pauseTimers.get(id));
    clearTimeout(this.maxTimers.get(id));
    this.pauseTimers.delete(id);
    this.maxTimers.delete(id);
  }

  /**
   * Save the draft as it is when the save starts.  With one running, queue a
   * single save after it (it takes whatever changed meanwhile).
   */
  private persistDraft(id: string): Promise<void> {
    const queued = this.queued.get(id);
    if (queued) return queued;
    const current = this.running.get(id);
    if (current) {
      const next = current.catch(() => {}).then(() => {
        this.queued.delete(id);
        return this.persistDraft(id);
      });
      this.queued.set(id, next);
      return next;
    }
    const save = this.saveOnce(id).finally(() => this.running.delete(id));
    this.running.set(id, save);
    return save;
  }

  private async saveOnce(id: string) {
    const draft = this.drafts.find(d => d.id === id);
    if (!draft) return;
    const rev = this.revisions.get(id) ?? 0;
    const started = Date.now();
    draft.saving = true;
    try {
      const uploaded = await api.saveDraft(draftInput(draft), true);
      // Changed while saving: still unsaved (its timers save it).
      if ((this.revisions.get(id) ?? 0) === rev) {
        draft.isDirty = false;
        draft.savedAt = Date.now();
        draft.savedLocally = !uploaded;
      }
    } finally {
      const left = SAVING_SHOWN_MS - (Date.now() - started);
      if (left > 0) await new Promise(r => setTimeout(r, left));
      draft.saving = false;
    }
  }

  /** Save a draft now (closing, collapsing). */
  async saveNow(id: string) {
    this.cancelAutoSave(id);
    await this.persistDraft(id);
  }

  // ── Close flow ────────────────────────────────────────────────────────────

  /**
   * Request to close a draft.  Always shows a dialog:
   * - With content → "Save draft?" (Save / Discard)
   * - Empty → "Discard draft?" (Keep / Discard)
   */
  requestClose(id: string) {
    const draft = this.drafts.find(d => d.id === id);
    if (!draft) return;
    this.pendingCloseId  = id;
    this.showCloseDialog = true;
  }

  private hasContent(draft: Draft): boolean {
    return draft.bodyText.trim().length > 0
      || draft.toAddress.trim().length > 0
      || draft.subject.trim().length > 0;
  }

  cancelClose() {
    this.showCloseDialog = false;
    this.pendingCloseId  = null;
  }

  /**
   * Save the pending draft and close it (from the dialog): it leaves the
   * draft bar, still in Drafts and in its conversation.  A new email only
   * this computer has (no recipient or subject yet, or not uploaded) stays
   * in the bar, the one place to open it again.
   */
  async savePending() {
    const id = this.pendingCloseId;
    if (!id) return;
    this.showCloseDialog = false;
    this.pendingCloseId  = null;

    await this.saveNow(id);

    if (this.activeDraftId === id) {
      this.activeDraftId    = null;
      this.composeFullscreen = false;
    }
    const draft = this.drafts.find(d => d.id === id);
    if (draft && (draft.replyToId !== null || !draft.savedLocally)) this.setClosed(draft, true);
  }

  /** Background the pending draft without saving (for empty drafts in the dialog). */
  keepPending() {
    const id = this.pendingCloseId;
    if (!id) return;
    this.showCloseDialog = false;
    this.pendingCloseId  = null;
    if (this.activeDraftId === id) {
      this.activeDraftId    = null;
      this.composeFullscreen = false;
    }
  }

  /** Discard the pending draft (from the dialog): deleted, with Undo. */
  discardPending() {
    const id = this.pendingCloseId;
    if (!id) return;
    this.showCloseDialog = false;
    this.pendingCloseId  = null;
    this.trashDraft(id);
  }

  /**
   * Delete a draft as Outlook does: its server copy moves to Deleted Items.
   * Undo (toast, or Ctrl+Z while Tokushi runs) brings it back as it was,
   * files and unsaved changes included, its server copy back in Drafts.
   */
  trashDraft(id: string) {
    const draft = this.drafts.find(d => d.id === id);
    if (!draft) return;
    const copy = $state.snapshot(draft) as Draft;
    // After a save of it in progress, which would put it back.
    const saving = this.queued.get(id) ?? this.running.get(id);
    this.cancelAutoSave(id);
    this.drafts = this.drafts.filter(d => d.id !== id);
    if (this.activeDraftId === id) {
      this.activeDraftId     = null;
      this.composeFullscreen = false;
    }
    const trashed = (async () => {
      await saving?.catch(() => {});
      return api.trashDraft(copy.accountId, id);
    })();
    trashed.catch(e => {
      // Nothing was deleted: it's back.
      if (!this.drafts.some(d => d.id === id)) this.drafts.push(copy);
      undoStore.error = `Couldn't delete the draft: ${errorMessage(e)}`;
    });
    undoStore.push({
      label: 'Draft deleted',
      run: async () => {
        const t = await trashed.catch(() => null);
        if (!t || this.drafts.some(d => d.id === id)) return;
        const row = await api.restoreDraft(draftInput(copy), t);
        // Changes the server hadn't seen yet are saved again.
        const unsaved = copy.isDirty || !!copy.savedLocally;
        this.drafts.push({ ...copy, attachments: row.attachments, saving: false, isDirty: unsaved });
        if (unsaved) this.scheduleAutoSave(id);
        // Saved again as an open draft: closed again, as it was.
        if (copy.closed) api.setDraftClosed(id, true).catch(e => console.error('[draftStore] set closed failed:', e));
      },
    });
  }

  // ── Compose pane geometry ─────────────────────────────────────────────────

  resizeCompose(delta: number) {
    this.composeHeight = Math.max(160, Math.min(600, this.composeHeight - delta));
  }

  toggleFullscreen() {
    this.composeFullscreen = !this.composeFullscreen;
    if (this.activeDraft?.replyToId != null) settingsStore.setGeneral({ replyFullPane: this.composeFullscreen });
  }

  // ── Send ──────────────────────────────────────────────────────────────────

  /**
   * Send the open draft from its own account: the compose pane closes and
   * the outbox takes it, to send after the account's delay (if it has one)
   * or, with `at` (Send later), at that time.
   */
  async send(at?: Date) {
    const draft = this.activeDraft;
    if (!draft || (draft.attaching ?? 0) > 0) return;
    if (![draft.toAddress, draft.ccAddress, draft.bccAddress].some(a => a.trim())) {
      draft.sendError = 'Add someone to send it to.';
      draft.sendErrorDetail = null;
      return;
    }
    const delay = settingsStore.getAccountSettings(draft.accountId).sendDelay;
    const input: OutgoingInput = {
      account_id:  draft.accountId,
      to_address:  draft.toAddress,
      cc_address:  draft.ccAddress,
      bcc_address: draft.bccAddress,
      subject:     draft.subject,
      body_html:   draft.isHtmlCapable && draft.bodyHtml ? prepareHtmlForSending(draft.bodyHtml) : null,
      body_text:   draft.bodyText || '(no content)',
      in_reply_to: draft.inReplyTo,
      reply_to_id: draft.replyToId,
      draft_id:    draft.id,
      send_at:     at ? at.toISOString() : delay > 0 ? new Date(Date.now() + delay * 1000).toISOString() : null,
      scheduled:   !!at,
    };
    const sent: Draft = { ...$state.snapshot(draft), saving: false, sendError: null, sendErrorDetail: null };

    this.cancelAutoSave(draft.id);
    this.drafts = this.drafts.filter(d => d.id !== draft.id);
    this.activeDraftId    = null;
    this.composeFullscreen = false;

    // A message that waits can outlast a restart: what comes back then (on
    // Edit, Cancel or a failure) is the saved draft, so save it as sent.
    if (input.send_at) {
      // Here only: an upload now would race the send.
      await api.saveDraft(draftInput(sent), false).catch(e => console.error('[draftStore] save before queuing failed:', e));
    }
    await outboxStore.send(sent, input);
  }

  clearSendError(id: string) {
    const draft = this.drafts.find(d => d.id === id);
    if (draft) { draft.sendError = null; draft.sendErrorDetail = null; }
  }

  /**
   * A message the outbox gave back (cancelled, or it failed): its draft
   * returns as a tab (with the error), unsaved changes included.
   */
  private async takeBack(o: Outgoing) {
    let draft: Draft | null = o.draft ? $state.snapshot(o.draft) as Draft : null;
    if (!draft && o.item.draft_id) {
      // Queued before a restart: the saved copy.
      const rows = await api.loadDrafts(o.item.account_id).catch(() => []);
      const row = rows.find(r => r.id === o.item.draft_id);
      draft = row ? fromRow(row) : null;
    }
    if (!draft) return;
    const failed = o.item.status === 'failed';
    const shown = this.drafts.find(d => d.id === draft.id);
    if (shown) {
      // Already listed (loaded at startup): just say why it's back.
      if (failed) { shown.sendError = sendProblem(o.item.error); shown.sendErrorDetail = o.item.error?.message ?? null; }
      this.setClosed(shown, false);
      return;
    }
    draft.sendError       = failed ? sendProblem(o.item.error) : null;
    draft.sendErrorDetail = failed ? (o.item.error?.message ?? null) : null;
    draft.isDirty         = !!o.draft;
    this.drafts.push(draft);
    this.setClosed(this.drafts[this.drafts.length - 1], false);
    if (o.draft) this.scheduleAutoSave(draft.id);
  }
}

export const draftStore = new DraftStore();
