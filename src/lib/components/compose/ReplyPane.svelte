<script lang="ts">
  import RichTextEditor from './RichTextEditor.svelte';
  import Modal from '$lib/components/ui/Modal.svelte';
  import { draftStore, type Draft } from '$lib/stores/draft.svelte';
  import { accountStore } from '$lib/stores/accounts.svelte';

  let { draft }: { draft: Draft } = $props();

  const isNewEmail = $derived(draft.replyToId === null);
  const fromEmail  = $derived(
    accountStore.accounts.find(a => a.id === draft.accountId)?.email ?? ''
  );
</script>

<div class="reply-pane">

  <!-- ── Header bar ──────────────────────────────────────────────────────────── -->
  <div class="reply-header">
    <div class="reply-header-left">
      {#if isNewEmail}
        <!-- Compose / pencil icon -->
        <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" style="opacity:0.5">
          <path d="M11 4H4a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-7"/>
          <path d="M18.5 2.5a2.121 2.121 0 0 1 3 3L12 15l-4 1 1-4 9.5-9.5z"/>
        </svg>
      {:else}
        <!-- Reply icon -->
        <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" style="opacity:0.5">
          <polyline points="9 17 4 12 9 7"/>
          <path d="M20 18v-2a4 4 0 0 0-4-4H4"/>
        </svg>
      {/if}
      <span class="reply-title">{isNewEmail ? 'New Email' : 'Reply'}</span>
      {#if draft.isDirty}
        <span class="draft-badge">Saving…</span>
      {:else if draft.savedAt}
        <span class="draft-badge">Draft saved</span>
      {/if}
    </div>

    <div class="reply-header-actions">
      <!-- Expand / compress toggle -->
      <button
        class="toolbar-btn"
        onclick={() => draftStore.toggleFullscreen()}
        title={draftStore.composeFullscreen ? 'Restore split view' : 'Expand to full screen'}
      >
        {#if draftStore.composeFullscreen}
          <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
            <polyline points="4 14 10 14 10 20"/>
            <polyline points="20 10 14 10 14 4"/>
            <line x1="10" y1="14" x2="3" y2="21"/>
            <line x1="21" y1="3" x2="14" y2="10"/>
          </svg>
        {:else}
          <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
            <polyline points="15 3 21 3 21 9"/>
            <polyline points="9 21 3 21 3 15"/>
            <line x1="21" y1="3" x2="14" y2="10"/>
            <line x1="3"  y1="21" x2="10" y2="14"/>
          </svg>
        {/if}
      </button>
      <!-- Close — triggers save/discard dialog if draft has content -->
      <button
        class="toolbar-btn"
        onclick={() => draftStore.requestClose(draft.id)}
        title="Close compose (saves as draft if non-empty)"
      >
        <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5">
          <line x1="18" y1="6"  x2="6"  y2="18"/>
          <line x1="6"  y1="6"  x2="18" y2="18"/>
        </svg>
      </button>
    </div>
  </div>

  <!-- ── Address & Subject fields ────────────────────────────────────────────── -->
  <div class="reply-fields">
    {#if isNewEmail}
      <div class="reply-field-row">
        <span class="reply-field-label">From</span>
        {#if accountStore.accounts.length > 1}
          <select
            class="reply-field-from-select"
            value={draft.accountId}
            disabled={draftStore.sending}
            onchange={(e) => draftStore.changeAccount(draft.id, (e.target as HTMLSelectElement).value)}
            title="Send from"
          >
            {#each accountStore.accounts as account (account.id)}
              <option value={account.id}>
                {account.display_name && account.display_name !== account.email
                  ? `${account.display_name} <${account.email}>`
                  : account.email}
              </option>
            {/each}
          </select>
        {:else}
          <span class="reply-field-from">{fromEmail}</span>
        {/if}
      </div>
    {/if}
    <div class="reply-field-row">
      <span class="reply-field-label">To</span>
      <input
        class="reply-field-input"
        type="email"
        value={draft.toAddress}
        oninput={(e) => draftStore.updateDraft(draft.id, { toAddress: (e.target as HTMLInputElement).value })}
        placeholder="recipient@example.com"
        disabled={draftStore.sending}
      />
    </div>
    <div class="reply-field-row">
      <span class="reply-field-label">Subject</span>
      <input
        class="reply-field-input"
        type="text"
        value={draft.subject}
        oninput={(e) => draftStore.updateDraft(draft.id, { subject: (e.target as HTMLInputElement).value })}
        disabled={draftStore.sending}
      />
    </div>
  </div>

  <!-- ── Plain-text-only warning banner ──────────────────────────────────────── -->
  {#if !draft.isHtmlCapable && !draft.plainTextWarningShown}
    <div class="reply-plain-warning" role="alert">
      <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
        <path d="M10.29 3.86L1.82 18a2 2 0 0 0 1.71 3h16.94a2 2 0 0 0 1.71-3L13.71 3.86a2 2 0 0 0-3.42 0z"/>
        <line x1="12" y1="9"  x2="12" y2="13"/>
        <line x1="12" y1="17" x2="12.01" y2="17"/>
      </svg>
      <span>The original email was plain text only — rich formatting is disabled.</span>
      <button
        class="reply-warning-dismiss"
        onclick={() => draftStore.updateDraft(draft.id, { plainTextWarningShown: true })}
      >Dismiss</button>
    </div>
  {/if}

  <!-- ── Editor area ─────────────────────────────────────────────────────────── -->
  <div class="reply-editor-area">
    {#key draft.editorRevision ?? 0}
      <RichTextEditor
        plaintextMode={!draft.isHtmlCapable}
        disabled={draftStore.sending}
        initialHtml={draft.bodyHtml}
        onUpdate={(html, text) => {
          draftStore.updateDraft(draft.id, { bodyHtml: html, bodyText: text });
        }}
      />
    {/key}
  </div>

  <!-- ── Send footer ─────────────────────────────────────────────────────────── -->
  <div class="reply-footer">
    <button
      class="reply-send-btn"
      disabled={draftStore.sending}
      onclick={() => draftStore.send()}
    >
      {#if draftStore.sending}
        <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" class="spin">
          <path d="M21 12a9 9 0 1 1-6.219-8.56"/>
        </svg>
        Sending…
      {:else}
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
{#if draftStore.sendError}
  <Modal
    open={true}
    title="Failed to Send"
    onclose={() => { draftStore.sendError = null; draftStore.sendErrorDetail = null; }}
  >
    {#snippet body()}
      <p class="modal-error-msg">{draftStore.sendError}</p>
      {#if draftStore.sendErrorDetail}
        <details class="modal-error-details">
          <summary>Technical details</summary>
          <pre>{draftStore.sendErrorDetail}</pre>
        </details>
      {/if}
    {/snippet}
    {#snippet footer()}
      <button
        class="modal-btn modal-btn-secondary"
        onclick={() => { draftStore.sendError = null; draftStore.sendErrorDetail = null; }}
      >Dismiss</button>
      <button
        class="modal-btn modal-btn-primary"
        disabled={draftStore.sending}
        onclick={() => draftStore.send()}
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

  .reply-header-left {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .reply-title {
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
    color: var(--text-tertiary);
    letter-spacing: var(--tracking-wider);
    text-transform: uppercase;
  }

  .draft-badge {
    font-size: var(--text-xs);
    color: var(--text-tertiary);
    opacity: 0.7;
    font-style: italic;
  }

  .reply-header-actions {
    display: flex;
    gap: 2px;
  }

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

  .reply-field-input:disabled { opacity: 0.5; }

  .reply-field-from-select {
    flex: 1;
    min-width: 0;
    padding: 2px 4px;
    margin-left: -4px;
    border: 1px solid transparent;
    border-radius: 4px;
    background: transparent;
    color: var(--text-primary);
    font: inherit;
    font-size: var(--text-sm);
    cursor: pointer;
  }

  .reply-field-from-select:hover,
  .reply-field-from-select:focus {
    border-color: var(--border-muted);
    background: var(--bg-overlay);
    outline: none;
  }

  .reply-field-from {
    flex: 1;
    font-size: var(--text-sm);
    color: var(--text-secondary);
    line-height: 1.5;
    pointer-events: none;
    user-select: text;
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

  .reply-warning-dismiss:hover { background: rgba(201, 154, 75, 0.15); }

  /* ── Editor ── */
  .reply-editor-area {
    flex: 1;
    overflow: hidden;
    display: flex;
    flex-direction: column;
  }

  /* ── Footer ── */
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
    color: var(--on-accent);
    border-color: var(--accent);
  }

  .reply-send-btn:disabled { opacity: 0.55; cursor: not-allowed; }

  @keyframes spin { to { transform: rotate(360deg); } }
  .spin { animation: spin 0.8s linear infinite; transform-origin: center; }

  /* ── Modal ── */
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
    color: var(--on-accent);
    border-color: var(--accent);
  }
  :global(.modal-btn-primary:disabled) { opacity: 0.5; cursor: not-allowed; }
  :global(.modal-btn-danger) {
    background: rgba(220, 60, 60, 0.1);
    border: 1px solid rgba(220, 60, 60, 0.35);
    color: var(--color-error);
  }
  :global(.modal-btn-danger:hover:not(:disabled)) {
    background: var(--color-error);
    color: #fff;
    border-color: var(--color-error);
  }
  :global(.modal-btn-danger:disabled) { opacity: 0.5; cursor: not-allowed; }
  :global(.modal-error-msg)     { margin: 0 0 10px; color: var(--text-secondary); }
  :global(.modal-error-details) { margin-top: 8px; }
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
