import { api, errorMessage, isErrorKind, type Draft as DraftRow } from '$lib/api';
import { settingsStore } from '$lib/stores/settings.svelte';

// ── Types ─────────────────────────────────────────────────────────────────────

export interface Draft {
  id:                    string;
  accountId:             string;
  /** Local id of the message this replies to (null = new email). */
  replyToId:             number | null;
  /** Folder of the message this replies to. */
  folderId:              string | null;
  toAddress:             string;
  subject:               string;
  bodyHtml:              string;
  bodyText:              string;
  inReplyTo:             string | null;
  isHtmlCapable:         boolean;
  plainTextWarningShown: boolean;
  savedAt:               number | null;  // unix ms
  isDirty:               boolean;
  /** Bumped when the body is replaced programmatically (editor remounts). */
  editorRevision?:       number;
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
    if (!p.style.margin)  p.style.margin  = '0';
    if (!p.style.padding) p.style.padding = '0';
    const isEmpty = p.childNodes.length === 0;
    const onlyBr  = p.childNodes.length === 1 && p.firstChild!.nodeName === 'BR';
    if (isEmpty || onlyBr) p.innerHTML = '&nbsp;';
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

  return doc.body.innerHTML;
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

  // Send state
  sending         = $state(false);
  sendError       = $state<string | null>(null);
  sendErrorDetail = $state<string | null>(null);

  // ── Derived ────────────────────────────────────────────────────────────────
  activeDraft = $derived(
    this.activeDraftId
      ? (this.drafts.find(d => d.id === this.activeDraftId) ?? null)
      : null
  );

  composeOpen = $derived(this.activeDraftId !== null);

  /** All drafts that are NOT the active one — shown as tabs. */
  backgroundedDrafts = $derived(
    this.drafts.filter(d => d.id !== this.activeDraftId)
  );

  // ── Auto-save timers (keyed by draft id) ──────────────────────────────────
  private autoSaveTimers = new Map<string, ReturnType<typeof setTimeout>>();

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
      const loaded: Draft[] = rows.map(r => ({
        id:                    r.id,
        accountId:             r.account_id,
        replyToId:             r.reply_to_id ?? null,
        folderId:              r.folder_id ?? null,
        toAddress:             r.to_address,
        subject:               r.subject,
        bodyHtml:              r.body_html ?? '',
        bodyText:              r.body_text,
        inReplyTo:             r.in_reply_to ?? null,
        isHtmlCapable:         r.is_html_capable,
        plainTextWarningShown: false,
        savedAt:               Date.now(),
        isDirty:               false,
      }));
      this.drafts = [...otherAccountDrafts, ...loaded];
    } catch (e) {
      console.error('[draftStore] loadForAccount failed:', e);
    }
  }

  // ── Open / restore ────────────────────────────────────────────────────────

  /** Body a new email starts with for an account (its signature, if any). */
  private newEmailBody(accountId: string): string {
    const acctSettings = settingsStore.getAccountSettings(accountId);
    const sig = acctSettings.signature && (acctSettings.signatureMode === 'new' || acctSettings.signatureMode === 'all')
      ? acctSettings.signature
      : '';
    return sig ? `<p><br></p>${sig}` : '';
  }

  /**
   * Send a new email from another account.  An untouched body switches to
   * the new account's signature; anything typed is kept.
   */
  changeAccount(id: string, accountId: string) {
    const draft = this.drafts.find(d => d.id === id);
    if (!draft || draft.accountId === accountId || draft.replyToId !== null) return;
    const untouched = draft.bodyHtml === this.newEmailBody(draft.accountId);
    draft.accountId = accountId;
    if (untouched) {
      draft.bodyHtml = this.newEmailBody(accountId);
      draft.editorRevision = (draft.editorRevision ?? 0) + 1;
    }
    draft.isDirty = true;
    this.scheduleAutoSave(id);
  }

  /** Open a blank new-email compose pane. */
  openNew(accountId: string) {
    const id = crypto.randomUUID();
    const useHtml = settingsStore.general.defaultFormat === 'html';
    const draft: Draft = {
      id,
      accountId,
      replyToId:             null,
      folderId:              null,
      toAddress:             '',
      subject:               '',
      bodyHtml:              this.newEmailBody(accountId),
      bodyText:              '',
      inReplyTo:             null,
      isHtmlCapable:         useHtml,
      plainTextWarningShown: false,
      savedAt:               null,
      isDirty:               false,
    };
    this.drafts.push(draft);
    this.activeDraftId    = id;
    this.composeFullscreen = false;
  }

  /**
   * Open a reply compose pane.
   * If a draft already exists for this message, restores it instead of creating
   * a new one.
   */
  openReply(
    accountId:     string,
    msg:           { id: number; folder_id: string; from_address: string; subject: string },
    isHtmlCapable: boolean,
    inReplyTo:     string | null = null,
  ) {
    // Restore existing draft for this message
    const existing = this.drafts.find(
      d => d.accountId === accountId && d.replyToId === msg.id
    );
    if (existing) {
      this.activeDraftId    = existing.id;
      this.composeFullscreen = false;
      return;
    }

    // Create a fresh draft
    const id = crypto.randomUUID();
    const cleanSubject = msg.subject.replace(/^(Re:\s*)+/i, '').trim();

    const acctSettings  = settingsStore.getAccountSettings(accountId);
    const replyFormat   = settingsStore.general.replyFormat;
    const effectiveHtml = replyFormat === 'html' ? true : isHtmlCapable;
    const sig = acctSettings.signature && acctSettings.signatureMode === 'all'
      ? acctSettings.signature
      : '';

    const draft: Draft = {
      id,
      accountId,
      replyToId:             msg.id,
      folderId:              msg.folder_id,
      toAddress:             msg.from_address,
      subject:               `Re: ${cleanSubject}`,
      bodyHtml:              sig ? `<p><br></p>${sig}` : '',
      bodyText:              '',
      inReplyTo,
      isHtmlCapable:         effectiveHtml,
      plainTextWarningShown: false,
      savedAt:               null,
      isDirty:               false,
    };

    this.drafts.push(draft);
    this.activeDraftId    = id;
    this.composeFullscreen = false;
  }

  /** Make a backgrounded draft active (opens the compose pane). */
  restoreDraft(id: string) {
    if (this.drafts.some(d => d.id === id)) {
      this.activeDraftId    = id;
      this.composeFullscreen = false;
    }
  }

  /**
   * Collapse the active draft to a tab without showing a dialog.
   * Saves if dirty, then clears the active slot.
   */
  async backgroundActive() {
    const id = this.activeDraftId;
    if (!id) return;
    const draft = this.drafts.find(d => d.id === id);
    if (draft?.isDirty) {
      // Fire-and-forget save; errors are logged inside persistDraft
      this.persistDraft(id).catch(e => console.error('[draftStore] backgroundActive save failed:', e));
    }
    this.activeDraftId    = null;
    this.composeFullscreen = false;
  }

  // ── Draft content updates ─────────────────────────────────────────────────

  /** Update mutable fields and schedule an auto-save. */
  updateDraft(
    id: string,
    fields: Partial<Pick<Draft,
      'toAddress' | 'subject' | 'bodyHtml' | 'bodyText' | 'plainTextWarningShown'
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

  private scheduleAutoSave(id: string) {
    const existing = this.autoSaveTimers.get(id);
    if (existing) clearTimeout(existing);

    const intervalMs = (settingsStore.general.autoSaveInterval ?? 30) * 1000;
    const timer = setTimeout(() => {
      this.autoSaveTimers.delete(id);
      this.persistDraft(id).catch(e => console.error('[draftStore] auto-save failed:', e));
    }, intervalMs);

    this.autoSaveTimers.set(id, timer);
  }

  private async persistDraft(id: string) {
    const draft = this.drafts.find(d => d.id === id);
    if (!draft) return;

    await api.saveDraft({
      id:              draft.id,
      account_id:      draft.accountId,
      reply_to_id:     draft.replyToId,
      folder_id:       draft.folderId,
      to_address:      draft.toAddress,
      subject:         draft.subject,
      body_html:       draft.bodyHtml || null,
      body_text:       draft.bodyText,
      in_reply_to:     draft.inReplyTo,
      is_html_capable: draft.isHtmlCapable,
    });

    draft.isDirty = false;
    draft.savedAt = Date.now();
  }

  /** Flush pending auto-save for a draft immediately. */
  async saveNow(id: string) {
    const timer = this.autoSaveTimers.get(id);
    if (timer) { clearTimeout(timer); this.autoSaveTimers.delete(id); }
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

  /** Save the pending draft to the background tab (from the dialog). */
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

  /** Discard the pending draft and delete it (from the dialog). */
  async discardPending() {
    const id = this.pendingCloseId;
    if (!id) return;
    this.showCloseDialog = false;
    this.pendingCloseId  = null;
    await this.discardDraft(id);
  }

  /** Permanently delete a draft. */
  async discardDraft(id: string) {
    const draft = this.drafts.find(d => d.id === id);
    if (!draft) return;

    // Cancel pending auto-save
    const timer = this.autoSaveTimers.get(id);
    if (timer) { clearTimeout(timer); this.autoSaveTimers.delete(id); }

    const idx = this.drafts.findIndex(d => d.id === id);
    if (idx !== -1) this.drafts.splice(idx, 1);

    if (this.activeDraftId === id) {
      this.activeDraftId    = null;
      this.composeFullscreen = false;
    }

    api.deleteDraft(draft.accountId, id).catch(e =>
      console.error('[draftStore] delete failed:', e)
    );
  }

  // ── Compose pane geometry ─────────────────────────────────────────────────

  resizeCompose(delta: number) {
    this.composeHeight = Math.max(160, Math.min(600, this.composeHeight - delta));
  }

  toggleFullscreen() {
    this.composeFullscreen = !this.composeFullscreen;
  }

  // ── Send ──────────────────────────────────────────────────────────────────

  /** Send the open draft from its own account. */
  async send() {
    const draft = this.activeDraft;
    if (!draft) return;

    this.sending         = true;
    this.sendError       = null;
    this.sendErrorDetail = null;

    try {
      await api.sendMessage({
        account_id:  draft.accountId,
        to_address:  draft.toAddress,
        subject:     draft.subject,
        body_html:   draft.isHtmlCapable && draft.bodyHtml ? prepareHtmlForSending(draft.bodyHtml) : null,
        body_text:   draft.bodyText || '(no content)',
        in_reply_to: draft.inReplyTo,
        draft_id:    draft.id,
      });

      // Remove from local store (backend already deleted from DB)
      const timer = this.autoSaveTimers.get(draft.id);
      if (timer) { clearTimeout(timer); this.autoSaveTimers.delete(draft.id); }
      const idx = this.drafts.findIndex(d => d.id === draft.id);
      if (idx !== -1) this.drafts.splice(idx, 1);

      this.activeDraftId    = null;
      this.composeFullscreen = false;
    } catch (err) {
      this.sendError = isErrorKind(err, 'auth')
        ? 'Your message could not be sent: the account needs you to sign in again (Settings → account → Sign in again).'
        : isErrorKind(err, 'network')
          ? 'Your message could not be sent. Check your connection and try again.'
          : 'Your message could not be sent.';
      this.sendErrorDetail = errorMessage(err);
    } finally {
      this.sending = false;
    }
  }
}

export const draftStore = new DraftStore();
