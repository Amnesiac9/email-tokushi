<script lang="ts">
  import RichTextEditor from './RichTextEditor.svelte';
  import Modal from '$lib/components/ui/Modal.svelte';
  import { replyStore } from '$lib/stores/reply.svelte';
  import { accountStore } from '$lib/stores/accounts.svelte';
</script>

<div class="reply-pane">

  <!-- ── Header bar ──────────────────────────────────────────────────────────── -->
  <div class="reply-header">
    <span class="reply-title">Reply</span>
    <div class="reply-header-actions">
      <!-- Expand / compress toggle -->
      <button
        class="toolbar-btn"
        onclick={() => replyStore.toggleFullscreen()}
        title={replyStore.fullscreen ? 'Restore split view' : 'Expand to full screen'}
      >
        {#if replyStore.fullscreen}
          <!-- Compress icon -->
          <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
            <polyline points="4 14 10 14 10 20"/>
            <polyline points="20 10 14 10 14 4"/>
            <line x1="10" y1="14" x2="3" y2="21"/>
            <line x1="21" y1="3" x2="14" y2="10"/>
          </svg>
        {:else}
          <!-- Expand icon -->
          <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
            <polyline points="15 3 21 3 21 9"/>
            <polyline points="9 21 3 21 3 15"/>
            <line x1="21" y1="3" x2="14" y2="10"/>
            <line x1="3"  y1="21" x2="10" y2="14"/>
          </svg>
        {/if}
      </button>
      <!-- Close -->
      <button class="toolbar-btn" onclick={() => replyStore.close()} title="Discard reply">
        <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5">
          <line x1="18" y1="6" x2="6" y2="18"/>
          <line x1="6"  y1="6" x2="18" y2="18"/>
        </svg>
      </button>
    </div>
  </div>

  <!-- ── Address & Subject fields ────────────────────────────────────────────── -->
  <div class="reply-fields">
    <div class="reply-field-row">
      <span class="reply-field-label">To</span>
      <input
        class="reply-field-input"
        type="email"
        bind:value={replyStore.toAddress}
        placeholder="recipient@example.com"
        disabled={replyStore.sending}
      />
    </div>
    <div class="reply-field-row">
      <span class="reply-field-label">Subject</span>
      <input
        class="reply-field-input"
        type="text"
        bind:value={replyStore.subject}
        disabled={replyStore.sending}
      />
    </div>
  </div>

  <!-- ── Plain-text-only warning banner ──────────────────────────────────────── -->
  {#if !replyStore.originalIsHtmlCapable && !replyStore.plainTextWarningShown}
    <div class="reply-plain-warning" role="alert">
      <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
        <path d="M10.29 3.86L1.82 18a2 2 0 0 0 1.71 3h16.94a2 2 0 0 0 1.71-3L13.71 3.86a2 2 0 0 0-3.42 0z"/>
        <line x1="12" y1="9"  x2="12" y2="13"/>
        <line x1="12" y1="17" x2="12.01" y2="17"/>
      </svg>
      <span>The original email was plain text only — rich formatting is disabled.</span>
      <button
        class="reply-warning-dismiss"
        onclick={() => (replyStore.plainTextWarningShown = true)}
      >Dismiss</button>
    </div>
  {/if}

  <!-- ── Editor area ─────────────────────────────────────────────────────────── -->
  <div class="reply-editor-area">
    <RichTextEditor
      plaintextMode={!replyStore.originalIsHtmlCapable}
      disabled={replyStore.sending}
      onUpdate={(html, text) => {
        replyStore.bodyHtml = html;
        replyStore.bodyText = text;
      }}
    />
  </div>

  <!-- ── Send footer ─────────────────────────────────────────────────────────── -->
  <div class="reply-footer">
    <button
      class="reply-send-btn"
      disabled={replyStore.sending}
      onclick={() => replyStore.send(accountStore.activeAccountId ?? '')}
    >
      {#if replyStore.sending}
        <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" class="spin">
          <path d="M21 12a9 9 0 1 1-6.219-8.56"/>
        </svg>
        Sending…
      {:else}
        <!-- Send arrow icon -->
        <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
          <line x1="22" y1="2" x2="11" y2="13"/>
          <polygon points="22 2 15 22 11 13 2 9 22 2"/>
        </svg>
        Send
      {/if}
    </button>
  </div>

</div>

<!-- ── Send-error modal ──────────────────────────────────────────────────────── -->
{#if replyStore.sendError}
  <Modal
    open={true}
    title="Failed to Send"
    onclose={() => { replyStore.sendError = null; replyStore.sendErrorDetail = null; }}
  >
    {#snippet body()}
      <p class="modal-error-msg">{replyStore.sendError}</p>
      {#if replyStore.sendErrorDetail}
        <details class="modal-error-details">
          <summary>Technical details</summary>
          <pre>{replyStore.sendErrorDetail}</pre>
        </details>
      {/if}
    {/snippet}

    {#snippet footer()}
      <button
        class="modal-btn modal-btn-secondary"
        onclick={() => { replyStore.sendError = null; replyStore.sendErrorDetail = null; }}
      >Dismiss</button>
      <button
        class="modal-btn modal-btn-primary"
        disabled={replyStore.sending}
        onclick={() => replyStore.send(accountStore.activeAccountId ?? '')}
      >Retry</button>
    {/snippet}
  </Modal>
{/if}

<style>
  .reply-pane {
    display: flex;
    flex-direction: column;
    height: 100%;
    overflow: hidden;
    background: var(--bg-elevated);
  }

  /* ── Header ── */
  .reply-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 4px 10px 4px 14px;
    border-bottom: 1px solid var(--border-subtle);
    flex-shrink: 0;
  }

  .reply-title {
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
    color: var(--text-tertiary);
    letter-spacing: var(--tracking-wider);
    text-transform: uppercase;
  }

  .reply-header-actions {
    display: flex;
    gap: 2px;
  }

  /* Inherit global toolbar-btn style (defined in MessageViewer) */
  .toolbar-btn {
    display: flex;
    align-items: center;
    gap: 5px;
    padding: 3px 8px;
    border: 1px solid transparent;
    border-radius: 4px;
    background: transparent;
    color: var(--text-secondary);
    font-size: var(--text-xs);
    cursor: pointer;
    line-height: 1;
    transition: background 0.1s, color 0.1s, border-color 0.1s;
  }

  .toolbar-btn:hover {
    background: var(--bg-overlay);
    color: var(--text-primary);
    border-color: var(--border-subtle);
  }

  /* ── Fields ── */
  .reply-fields {
    flex-shrink: 0;
    border-bottom: 1px solid var(--border-subtle);
  }

  .reply-field-row {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 5px 14px;
    border-bottom: 1px solid var(--border-subtle);
  }

  .reply-field-row:last-child {
    border-bottom: none;
  }

  .reply-field-label {
    font-size: var(--text-xs);
    color: var(--text-tertiary);
    min-width: 46px;
    flex-shrink: 0;
  }

  .reply-field-input {
    flex: 1;
    background: transparent;
    border: none;
    outline: none;
    color: var(--text-primary);
    font-size: var(--text-sm);
    font-family: var(--font-sans);
    line-height: 1.5;
    padding: 0;
  }

  .reply-field-input:disabled {
    opacity: 0.5;
  }

  /* ── Warning banner ── */
  .reply-plain-warning {
    display: flex;
    align-items: center;
    gap: 7px;
    padding: 7px 14px;
    background: rgba(201, 154, 75, 0.12);
    border-bottom: 1px solid rgba(201, 154, 75, 0.25);
    color: var(--color-warning);
    font-size: var(--text-xs);
    flex-shrink: 0;
  }

  .reply-warning-dismiss {
    margin-left: auto;
    background: transparent;
    border: 1px solid rgba(201, 154, 75, 0.35);
    border-radius: 4px;
    color: var(--color-warning);
    font-size: var(--text-xs);
    padding: 2px 8px;
    cursor: pointer;
    transition: background 80ms;
    flex-shrink: 0;
  }

  .reply-warning-dismiss:hover {
    background: rgba(201, 154, 75, 0.15);
  }

  /* ── Editor ── */
  .reply-editor-area {
    flex: 1;
    overflow: hidden;
    display: flex;
    flex-direction: column;
  }

  /* ── Send footer ── */
  .reply-footer {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    padding: 6px 12px;
    border-top: 1px solid var(--border-subtle);
    flex-shrink: 0;
  }

  .reply-send-btn {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 5px 16px;
    border: 1px solid var(--accent-border);
    border-radius: 5px;
    background: var(--accent-dim);
    color: var(--accent);
    font-size: var(--text-sm);
    font-family: var(--font-sans);
    cursor: pointer;
    transition: background 0.1s, color 0.1s, border-color 0.1s;
    line-height: 1;
  }

  .reply-send-btn:hover:not(:disabled) {
    background: var(--accent);
    color: var(--bg-base);
    border-color: var(--accent);
  }

  .reply-send-btn:disabled {
    opacity: 0.55;
    cursor: not-allowed;
  }

  @keyframes spin {
    to { transform: rotate(360deg); }
  }

  .spin {
    animation: spin 0.8s linear infinite;
    transform-origin: center;
  }

  /* ── Modal buttons ── */
  :global(.modal-btn) {
    padding: 5px 16px;
    border-radius: 5px;
    font-size: var(--text-sm);
    font-family: var(--font-sans);
    cursor: pointer;
    transition: background 0.1s, color 0.1s;
    line-height: 1.5;
  }

  :global(.modal-btn-secondary) {
    background: transparent;
    border: 1px solid var(--border-muted);
    color: var(--text-secondary);
  }

  :global(.modal-btn-secondary:hover) {
    background: var(--bg-inset);
    color: var(--text-primary);
  }

  :global(.modal-btn-primary) {
    background: var(--accent-dim);
    border: 1px solid var(--accent-border);
    color: var(--accent);
  }

  :global(.modal-btn-primary:hover:not(:disabled)) {
    background: var(--accent);
    color: var(--bg-base);
    border-color: var(--accent);
  }

  :global(.modal-btn-primary:disabled) {
    opacity: 0.5;
    cursor: not-allowed;
  }

  :global(.modal-error-msg) {
    margin: 0 0 10px;
    color: var(--text-secondary);
  }

  :global(.modal-error-details) {
    margin-top: 8px;
  }

  :global(.modal-error-details summary) {
    font-size: var(--text-xs);
    color: var(--text-tertiary);
    cursor: pointer;
    user-select: none;
    margin-bottom: 6px;
  }

  :global(.modal-error-details pre) {
    font-family: var(--font-mono);
    font-size: var(--text-xs);
    color: var(--color-error);
    background: var(--bg-inset);
    border: 1px solid var(--border-subtle);
    border-radius: 4px;
    padding: 8px 10px;
    overflow-x: auto;
    white-space: pre-wrap;
    word-break: break-all;
    margin: 0;
  }
</style>
