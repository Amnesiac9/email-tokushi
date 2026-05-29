import { sendReply } from '$lib/utils/tauri';

class ReplyStore {
  // ── Pane visibility ─────────────────────────────────────────────────────────
  open        = $state(false);
  fullscreen  = $state(false);

  /** Height of the compose pane in pixels (resizable via drag). */
  composeHeight = $state(280);

  // ── Draft fields ─────────────────────────────────────────────────────────────
  toAddress   = $state('');
  subject     = $state('');
  /** HTML body set by RichTextEditor; empty string when plain-text mode. */
  bodyHtml    = $state('');
  /** Plain-text body — always populated; used as fallback or when plain-text only. */
  bodyText    = $state('');
  inReplyTo   = $state<string | null>(null);

  // ── HTML capability ──────────────────────────────────────────────────────────
  /** Whether the original sender's email had an HTML part. */
  originalIsHtmlCapable  = $state(true);
  /** Set to true once the user dismisses the plain-text warning banner. */
  plainTextWarningShown  = $state(false);

  // ── Send state ───────────────────────────────────────────────────────────────
  sending         = $state(false);
  /** User-facing friendly error message; `null` when no error. */
  sendError       = $state<string | null>(null);
  /** Technical SMTP error detail shown in the collapsible modal section. */
  sendErrorDetail = $state<string | null>(null);

  // ── Actions ──────────────────────────────────────────────────────────────────

  /**
   * Open the reply pane for a message.
   * Normalises the subject so "Re: Re: Hello" becomes "Re: Hello".
   */
  openReply(
    fromAddress:     string,
    originalSubject: string,
    isHtmlCapable:   boolean,
    inReplyTo:       string | null = null,
  ) {
    const cleanSubject = originalSubject.replace(/^(Re:\s*)+/i, '').trim();
    this.subject                = `Re: ${cleanSubject}`;
    this.toAddress              = fromAddress;
    this.inReplyTo              = inReplyTo;
    this.originalIsHtmlCapable  = isHtmlCapable;
    this.plainTextWarningShown  = false;
    this.bodyHtml               = '';
    this.bodyText               = '';
    this.sendError              = null;
    this.sendErrorDetail        = null;
    this.open                   = true;
    this.fullscreen             = false;
  }

  close() {
    this.open        = false;
    this.fullscreen  = false;
    this.sendError   = null;
    this.sendErrorDetail = null;
  }

  toggleFullscreen() {
    this.fullscreen = !this.fullscreen;
  }

  /**
   * Adjust the compose pane height by `delta` pixels.
   * Dragging upward produces a negative delta (pane grows), downward shrinks it.
   */
  resizeCompose(delta: number) {
    this.composeHeight = Math.max(160, Math.min(600, this.composeHeight - delta));
  }

  /** Send the composed reply.  Closes the pane on success. */
  async send(accountId: string) {
    this.sending         = true;
    this.sendError       = null;
    this.sendErrorDetail = null;

    try {
      await sendReply({
        accountId,
        toAddress: this.toAddress,
        subject:   this.subject,
        bodyHtml:  this.originalIsHtmlCapable && this.bodyHtml ? this.bodyHtml : null,
        bodyText:  this.bodyText || '(no content)',
        inReplyTo: this.inReplyTo,
      });
      this.close();
    } catch (err) {
      this.sendError       = 'Your reply could not be sent. Check your connection and try again.';
      this.sendErrorDetail = String(err);
    } finally {
      this.sending = false;
    }
  }
}

export const replyStore = new ReplyStore();
