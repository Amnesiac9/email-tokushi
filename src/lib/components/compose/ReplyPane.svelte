<script lang="ts">
  import { onMount, untrack } from 'svelte';
  import RichTextEditor from './RichTextEditor.svelte';
  import QuotePreview from './QuotePreview.svelte';
  import RecipientField from './RecipientField.svelte';
  import SendLater from './SendLater.svelte';
  import Icon from '$lib/components/ui/Icon.svelte';
  import { draftStore, type Draft } from '$lib/stores/draft.svelte';
  import { fileDropStore, nativeFileDrops } from '$lib/stores/fileDrop.svelte';
  import { accountStore } from '$lib/stores/accounts.svelte';
  import { settingsStore } from '$lib/stores/settings.svelte';
  import { uiStore } from '$lib/stores/ui.svelte';
  import { messageStore } from '$lib/stores/messages.svelte';
  import { senderName } from '$lib/messageList';
  import type { MessageSummary } from '$lib/api';

  let { draft }: { draft: Draft } = $props();

  // The message replied to (fixed for a draft).  Read once: while the pane
  // closes (draft collapsed to a tab), `draft` is already null.
  const replyToId = untrack(() => draft.replyToId);

  const fromEmail = $derived(accountStore.accounts.find(a => a.id === draft.accountId)?.email ?? '');
  const title = $derived(draft.kind === 'reply' ? 'Reply' : draft.kind === 'forward' ? 'Forward' : 'New email');
  const sendDelay = $derived(settingsStore.getAccountSettings(draft.accountId).sendDelay);
  const sendTitle = $derived(sendDelay > 0
    ? `Send (Ctrl+Enter): it waits ${sendDelay < 60 ? `${sendDelay} seconds` : sendDelay === 60 ? '1 minute' : `${sendDelay / 60} minutes`}, so you can cancel it`
    : 'Send (Ctrl+Enter)');
  const titleIcon = $derived(draft.kind === 'reply' ? 'reply' : draft.kind === 'forward' ? 'forward' : 'draft');

  let showSendLater = $state(false);
  let sendLaterBtn  = $state<HTMLButtonElement | null>(null);

  // Cc / Bcc rows: shown when they have something, or when asked for.
  let showCc  = $state(false);
  let showBcc = $state(false);
  const ccOpen  = $derived(showCc || draft.ccAddress !== '');
  const bccOpen = $derived(showBcc || draft.bccAddress !== '');

  let toInput = $state<HTMLInputElement | null>(null);
  let ccInput = $state<HTMLInputElement | null>(null);
  let bccInput = $state<HTMLInputElement | null>(null);

  // Replies start in the text; new mail and forwards need a recipient first.
  const focusEditor = $derived(draft.kind === 'reply' || draft.toAddress.trim() !== '');
  onMount(() => {
    if (!focusEditor) toInput?.focus();
  });

  async function openRow(row: 'cc' | 'bcc') {
    if (row === 'cc') showCc = true;
    else showBcc = true;
    await Promise.resolve();
    (row === 'cc' ? ccInput : bccInput)?.focus();
  }

  // ── Replying to an older message, or one you've answered (as Outlook warns) ──
  let staleDismissed = $state(false);
  const stale = $derived.by(() => {
    if (draft.kind !== 'reply' || replyToId === null || staleDismissed) return null;
    const original = messageStore.find(replyToId);
    const thread = original && messageStore.threadOf(original);
    if (!original || !thread) return null;
    const at = Date.parse(original.date);
    const later = thread
      .filter(m => m.id !== original.id && Date.parse(m.date) > at
        && !(original.internet_message_id && m.internet_message_id === original.internet_message_id))
      .sort((a, b) => Date.parse(b.date) - Date.parse(a.date));
    const fromOthers = later.filter(m => !messageStore.isMine(m));
    const yourReply = messageStore.replyOf(original);
    if (!fromOthers.length && !yourReply) return null;
    return { latest: fromOthers[0] ?? null, yourReply: yourReply ?? null };
  });

  function when(m: MessageSummary): string {
    return new Date(m.date).toLocaleString([], { weekday: 'short', month: 'numeric', day: 'numeric', hour: 'numeric', minute: '2-digit' });
  }

  /** Show a message of the conversation (this draft waits as a tab meanwhile). */
  function show(m: MessageSummary) {
    if (m.conversation_id && !messageStore.isExpanded(m)) messageStore.toggleExpanded(m);
    messageStore.select(m.id);
  }

  function formatSize(bytes: number): string {
    if (bytes < 1024) return `${bytes} B`;
    if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
    return `${(bytes / (1024 * 1024)).toFixed(1)} MB`;
  }

  // ── Signatures for the Insert signature dropdown ──────────────────────────
  function signatureOf(accountId: string) {
    const html = settingsStore.getAccountSettings(accountId).signature;
    return html.trim() ? [{ accountId, label: accountStore.nameOf(accountId), html }] : [];
  }
  const ownSignatures = $derived(signatureOf(draft.accountId));
  const otherSignatures = $derived(
    accountStore.mailAccounts.filter(a => a.id !== draft.accountId).flatMap(a => signatureOf(a.id)),
  );

  // ── Files dropped anywhere on the pane are attached (pictures too: paste
  //    them, or use Insert image, to put them in the text) ──────────────────
  let dropping = $state(false);
  /** dragenter / dragleave come for every child; count them to know when the drag left. */
  let dragDepth = 0;
  /** Files are dragged (WebKitGTK shows a file manager's drag as addresses only). */
  function hasFiles(e: DragEvent): boolean {
    const types = [...(e.dataTransfer?.types ?? [])];
    return types.includes('Files') || (nativeFileDrops && types.includes('text/uri-list'));
  }
  function onDragEnter(e: DragEvent) {
    if (!hasFiles(e)) return;
    dragDepth++;
    dropping = true;
    fileDropStore.over(draft.id);
  }
  function onDragLeave(e: DragEvent) {
    if (!hasFiles(e)) return;
    dragDepth = Math.max(0, dragDepth - 1);
    if (dragDepth === 0) dropping = false;
  }
  function onDragOver(e: DragEvent) {
    if (!hasFiles(e)) return;
    e.preventDefault();
    if (e.dataTransfer) e.dataTransfer.dropEffect = 'copy';
    dropping = true;
    fileDropStore.over(draft.id);
  }
  function onDrop(e: DragEvent) {
    if (!hasFiles(e)) return;
    e.preventDefault();
    dragDepth = 0;
    dropping = false;
    const files = [...(e.dataTransfer?.files ?? [])];
    if (files.length) draftStore.attachFiles(draft.id, files);
  }
  /** A drag that ended elsewhere (Esc, dropped outside the window). */
  function endDrag() {
    dragDepth = 0;
    dropping = false;
  }
  // Where Tauri takes the drop, the page gets no drop event: end it then.
  $effect(() => {
    if (fileDropStore.ended) untrack(endDrag);
  });

  function onKeydown(e: KeyboardEvent) {
    if (e.key === 'Enter' && (e.ctrlKey || e.metaKey)) {
      e.preventDefault();
      draftStore.send();
    }
  }
</script>

<!-- The original, as it will be quoted under the reply (added when sending);
     it carries the thread's history when its sender quoted it. -->
{#snippet quoted()}
  {#if replyToId !== null}
    <QuotePreview messageId={replyToId} />
  {/if}
{/snippet}

<svelte:window ondragend={endDrag} ondrop={endDrag} />

<!-- svelte-ignore a11y_no_noninteractive_element_interactions (file drops, Ctrl+Enter) -->
<div
  class="reply-pane"
  role="region"
  aria-label={title}
  ondragenter={onDragEnter}
  ondragover={onDragOver}
  ondragleave={onDragLeave}
  ondrop={onDrop}
  onkeydown={onKeydown}
>

  <!-- ── Header: what this is, who it's from, Send, and the pane buttons ──── -->
  <div class="reply-header">
    <span class="reply-title"><Icon name={titleIcon} size={12} /> {title}</span>

    <span class="reply-from">
      <span class="reply-from-label">From</span>
      {#if accountStore.mailAccounts.length > 1}
        <select
          class="reply-from-select"
          value={draft.accountId}
          onchange={(e) => draftStore.changeAccount(draft.id, (e.target as HTMLSelectElement).value)}
          title="Send from"
        >
          {#each accountStore.mailAccounts as account (account.id)}
            <option value={account.id}>
              {account.display_name && account.display_name !== account.email
                ? `${account.display_name} <${account.email}>`
                : account.email}
            </option>
          {/each}
        </select>
      {:else}
        <span class="reply-from-email">{fromEmail}</span>
      {/if}
    </span>

    <!-- Saving, then when it was saved: to your Drafts folder, or only on this
         computer (no recipient or subject yet, or the server was out of reach). -->
    {#if draft.saving || draft.savedAt}
      {@const at = draft.savedAt ? new Date(draft.savedAt).toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' }) : ''}
      <span
        class="draft-badge"
        title={draft.savedLocally ? "Not in your Drafts folder yet: it needs a recipient and a subject, or the server couldn't be reached. The next save tries again." : undefined}
      >
        {#if draft.saving}
          <span class="draft-spinner" aria-hidden="true"></span>
        {:else}
          <Icon name="check" size={11} strokeWidth={2.5} />
        {/if}
        <!-- Both texts share one cell, so the badge keeps its width while saving. -->
        <span class="draft-badge-text">
          <span class:off={!draft.saving} aria-hidden={!draft.saving}>Saving…</span>
          <span class:off={draft.saving} aria-hidden={draft.saving}>
            {#if !draft.savedAt}{:else if draft.savedLocally}Saved on this computer {at}{:else}Draft saved {at}{/if}
          </span>
        </span>
      </span>
    {/if}

    <span class="reply-header-gap"></span>

    <div class="reply-send-group">
      <button
        class="reply-send-btn"
        disabled={(draft.attaching ?? 0) > 0}
        title={(draft.attaching ?? 0) > 0 ? 'Waiting for attachments…' : sendTitle}
        onclick={() => draftStore.send()}
      >
        <Icon name="send" size={13} />
        Send
      </button>
      <button
        bind:this={sendLaterBtn}
        class="reply-send-btn reply-send-more"
        class:open={showSendLater}
        disabled={(draft.attaching ?? 0) > 0}
        title="Send later"
        aria-label="Send later"
        aria-expanded={showSendLater}
        onclick={() => (showSendLater = !showSendLater)}
      >
        <Icon name="arrowDown" size={12} strokeWidth={2.5} />
      </button>
    </div>
    <button
      class="toolbar-btn"
      onclick={() => draftStore.toggleFullscreen()}
      title={draftStore.composeFullscreen ? 'Show the message above' : 'Use the whole pane'}
    >
      <Icon name={draftStore.composeFullscreen ? 'minimize' : 'maximize'} size={13} />
    </button>
    <button
      class="toolbar-btn"
      onclick={() => draftStore.requestClose(draft.id)}
      title="Close (keeps it as a draft if it has anything in it)"
    >
      <Icon name="close" size={13} strokeWidth={2.5} />
    </button>
  </div>

  <!-- ── Recipients and subject ──────────────────────────────────────────────── -->
  <div class="reply-fields">
    <div class="reply-field-row">
      <span class="reply-field-label">To</span>
      <RecipientField
        bind:inputEl={toInput}
        label="To"
        accountId={draft.accountId}
        value={draft.toAddress}
        onchange={(v) => draftStore.updateDraft(draft.id, { toAddress: v })}
        placeholder="Add recipients"
      />
      <!-- Out of the Tab order: Tab goes from To to Subject (or the open Cc / Bcc rows). -->
      {#if !ccOpen}<button class="field-toggle" type="button" tabindex="-1" onclick={() => openRow('cc')}>Cc</button>{/if}
      {#if !bccOpen}<button class="field-toggle" type="button" tabindex="-1" onclick={() => openRow('bcc')}>Bcc</button>{/if}
    </div>
    {#if ccOpen}
      <div class="reply-field-row">
        <span class="reply-field-label">Cc</span>
        <RecipientField
          bind:inputEl={ccInput}
          label="Cc"
          accountId={draft.accountId}
          value={draft.ccAddress}
          onchange={(v) => draftStore.updateDraft(draft.id, { ccAddress: v })}
        />
      </div>
    {/if}
    {#if bccOpen}
      <div class="reply-field-row">
        <span class="reply-field-label">Bcc</span>
        <RecipientField
          bind:inputEl={bccInput}
          label="Bcc"
          accountId={draft.accountId}
          value={draft.bccAddress}
          onchange={(v) => draftStore.updateDraft(draft.id, { bccAddress: v })}
        />
      </div>
    {/if}
    <div class="reply-field-row">
      <span class="reply-field-label">Subject</span>
      <input
        class="reply-field-input"
        type="text"
        value={draft.subject}
        oninput={(e) => draftStore.updateDraft(draft.id, { subject: (e.target as HTMLInputElement).value })}
      />
    </div>
  </div>

  <!-- ── Attachments ─────────────────────────────────────────────────────────── -->
  {#if draft.attachments.length > 0 || (draft.attaching ?? 0) > 0}
    <div class="reply-attachments">
      {#each draft.attachments as att (att.id)}
        <span class="attachment-chip" title={att.name}>
          <Icon name="paperclip" size={12} />
          <span class="attachment-name">{att.name}</span>
          <span class="attachment-size">{formatSize(att.size)}</span>
          <button
            type="button"
            class="attachment-remove"
            aria-label="Remove {att.name}"
            title="Remove"
            onclick={() => draftStore.removeAttachment(draft.id, att.id)}
          ><Icon name="close" size={11} strokeWidth={2.5} /></button>
        </span>
      {/each}
      {#if (draft.attaching ?? 0) > 0}
        <span class="attachment-chip attaching">Attaching…</span>
      {/if}
    </div>
  {/if}

  {#if draft.sendError}
    <div class="reply-send-error" role="alert">
      <Icon name="alert" size={13} />
      <div class="reply-send-error-text">
        <span>{draft.sendError}</span>
        {#if draft.sendErrorDetail}
          <details>
            <summary>Details</summary>
            <pre>{draft.sendErrorDetail}</pre>
          </details>
        {/if}
      </div>
      <button class="reply-warning-dismiss" onclick={() => draftStore.clearSendError(draft.id)}>Dismiss</button>
    </div>
  {/if}

  {#if draftStore.notice}
    <div class="reply-plain-warning" role="alert">
      <span>{draftStore.notice}</span>
      <button class="reply-warning-dismiss" onclick={() => (draftStore.notice = null)}>Dismiss</button>
    </div>
  {/if}

  {#if stale}
    {@const { latest, yourReply } = stale}
    <div class="reply-plain-warning reply-stale" role="status">
      <Icon name="alert" size={13} />
      <span class="reply-stale-text">
        {#if yourReply && latest}
          You already replied to this message ({when(yourReply)}), and it isn't the latest: {senderName(latest)} wrote since, {when(latest)}.
        {:else if yourReply}
          You already replied to this message, {when(yourReply)}.
        {:else if latest}
          This isn't the latest message in the conversation: {senderName(latest)} wrote since, {when(latest)}.
        {/if}
      </span>
      {#if latest}
        <button class="reply-warning-dismiss" onclick={() => show(latest)}>Open latest</button>
      {:else if yourReply}
        <button class="reply-warning-dismiss" onclick={() => show(yourReply)}>View your reply</button>
      {/if}
      <button class="reply-warning-dismiss reply-stale-close" onclick={() => (staleDismissed = true)}>Dismiss</button>
    </div>
  {/if}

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

  <!-- ── Editor (the quoted original scrolls with it) ────────────────────────── -->
  <div class="reply-editor-area">
    {#key draft.editorRevision ?? 0}
      <RichTextEditor
        plaintextMode={!draft.isHtmlCapable}
        initialHtml={draft.bodyHtml}
        autofocus={focusEditor}
        placeholder={draft.kind === 'new' ? 'Write your email…' : draft.kind === 'forward' ? 'Add a message…' : 'Write your reply…'}
        signatures={ownSignatures}
        {otherSignatures}
        onSetUpSignature={() => uiStore.openSettings({ type: 'account', accountId: draft.accountId })}
        onAttach={(files) => draftStore.attachFiles(draft.id, files)}
        onUpdate={(html, text) => {
          draftStore.updateDraft(draft.id, { bodyHtml: html, bodyText: text });
        }}
        after={replyToId !== null ? quoted : undefined}
      />
    {/key}
    {#if dropping}
      <!-- Over the editor while files are dragged in: they're attached, not put in the text. -->
      <div class="drop-overlay" role="presentation">
        <div class="drop-card">
          <Icon name="paperclip" size={22} />
          <span class="drop-title">Drop to attach</span>
          <span class="drop-hint">Files are added as attachments. To put a picture in the text, paste it or use Insert image.</span>
        </div>
      </div>
    {/if}
  </div>

</div>

{#if showSendLater && sendLaterBtn}
  <SendLater
    anchorEl={sendLaterBtn}
    accountId={draft.accountId}
    onpick={(at) => draftStore.send(at)}
    onclose={() => (showSendLater = false)}
  />
{/if}

<style>
  .reply-pane {
    display: flex;
    flex-direction: column;
    height: 100%;
    overflow: hidden;
    background: var(--bg-elevated);
  }

  /* ── Files dragged over the pane ── */
  .drop-overlay {
    position: absolute;
    inset: 6px;
    z-index: 20;
    display: flex;
    align-items: center;
    justify-content: center;
    border: 2px dashed var(--accent);
    border-radius: 8px;
    background: color-mix(in srgb, var(--bg-elevated) 82%, var(--accent));
    /* Takes the drag from the editor (so it shows no caret where the file
       would go); the drop reaches the pane through it. */
  }

  .drop-card {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 6px;
    max-width: 320px;
    padding: 16px;
    color: var(--accent);
    text-align: center;
  }

  .drop-title {
    font-size: var(--text-base);
    font-weight: var(--weight-semibold);
  }

  .drop-hint {
    font-size: var(--text-xs);
    line-height: var(--leading-normal);
    color: var(--text-secondary);
  }

  /* ── Header: title, From, saved state … Send, pane buttons ── */
  .reply-header {
    display: flex;
    align-items: center;
    gap: 10px;
    padding: 5px 8px 5px 14px;
    border-bottom: 1px solid var(--border-subtle);
    flex-shrink: 0;
    min-width: 0;
  }

  .reply-title {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
    color: var(--text-tertiary);
    letter-spacing: var(--tracking-wider);
    text-transform: uppercase;
    white-space: nowrap;
  }

  .reply-from {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    min-width: 0;
    font-size: var(--text-sm);
  }

  .reply-from-label {
    font-size: var(--text-xs);
    color: var(--text-tertiary);
  }

  .reply-from-select {
    min-width: 0;
    max-width: 320px;
    padding: 2px 4px;
    border: 1px solid transparent;
    border-radius: 4px;
    background: transparent;
    color: var(--text-primary);
    font: inherit;
    font-size: var(--text-sm);
    text-overflow: ellipsis;
    cursor: pointer;
  }

  .reply-from-select:hover,
  .reply-from-select:focus {
    border-color: var(--border-muted);
    background: var(--bg-overlay);
    outline: none;
  }

  .reply-from-email {
    color: var(--text-secondary);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .draft-badge {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    flex-shrink: 0;
    font-size: var(--text-xs);
    color: var(--text-tertiary);
    opacity: 0.7;
    font-style: italic;
    white-space: nowrap;
  }

  .draft-badge-text { display: inline-grid; }
  .draft-badge-text > span { grid-area: 1 / 1; }
  .draft-badge-text > .off { visibility: hidden; }

  .draft-spinner {
    width: 9px;
    height: 9px;
    margin: 1px;
    border: 1.5px solid currentColor;
    border-right-color: transparent;
    border-radius: 50%;
    animation: draft-spin 0.8s linear infinite;
  }

  @keyframes draft-spin { to { transform: rotate(360deg); } }

  .reply-header-gap { flex: 1; }

  .field-toggle {
    padding: 1px 6px;
    border: 1px solid transparent;
    border-radius: 4px;
    background: none;
    color: var(--text-tertiary);
    font: inherit;
    font-size: var(--text-xs);
    cursor: pointer;
  }

  .field-toggle:hover {
    color: var(--text-primary);
    border-color: var(--border-subtle);
    background: var(--bg-overlay);
  }

  /* ── Attachments ── */
  .reply-attachments {
    display: flex;
    flex-wrap: wrap;
    gap: 6px;
    padding: 6px 14px;
    border-bottom: 1px solid var(--border-subtle);
    flex-shrink: 0;
  }

  .attachment-chip {
    display: inline-flex;
    align-items: center;
    gap: 5px;
    max-width: 260px;
    padding: 3px 4px 3px 8px;
    border: 1px solid var(--border-muted);
    border-radius: 5px;
    background: var(--bg-overlay);
    color: var(--text-secondary);
    font-size: var(--text-xs);
  }

  .attachment-chip.attaching {
    padding-right: 8px;
    font-style: italic;
    color: var(--text-tertiary);
  }

  .attachment-name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-primary);
  }

  .attachment-size {
    color: var(--text-tertiary);
    white-space: nowrap;
  }

  .attachment-remove {
    display: flex;
    padding: 2px;
    border: none;
    border-radius: 3px;
    background: none;
    color: var(--text-tertiary);
    cursor: pointer;
  }

  .attachment-remove:hover {
    color: var(--color-error);
    background: color-mix(in srgb, var(--color-error) 12%, transparent);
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

  .reply-send-error {
    display: flex;
    align-items: flex-start;
    gap: 7px;
    padding: 7px 14px;
    background: color-mix(in srgb, var(--color-error) 12%, transparent);
    border-bottom: 1px solid color-mix(in srgb, var(--color-error) 28%, transparent);
    color: var(--color-error);
    font-size: var(--text-xs);
    flex-shrink: 0;
  }

  .reply-send-error > :global(svg) { margin-top: 1px; flex-shrink: 0; }

  .reply-send-error-text {
    flex: 1;
    min-width: 0;
    color: var(--text-primary);
  }

  .reply-send-error summary {
    margin-top: 3px;
    color: var(--text-tertiary);
    cursor: pointer;
  }

  .reply-send-error pre {
    margin: 4px 0 0;
    white-space: pre-wrap;
    word-break: break-word;
    color: var(--text-secondary);
    font-size: 11px;
  }

  .reply-send-error .reply-warning-dismiss {
    border-color: color-mix(in srgb, var(--color-error) 35%, transparent);
    color: var(--color-error);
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

  .reply-stale-text { flex: 1; min-width: 0; }
  .reply-stale .reply-warning-dismiss + .reply-warning-dismiss { margin-left: 0; }

  /* ── Editor ── */
  .reply-editor-area {
    position: relative;
    flex: 1;
    overflow: hidden;
    display: flex;
    flex-direction: column;
  }

  .reply-send-btn {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 5px 14px;
    flex-shrink: 0;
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

  /* Send | ▾ (Send later) */
  .reply-send-group {
    display: flex;
    flex-shrink: 0;
  }

  .reply-send-group .reply-send-btn:first-child {
    border-top-right-radius: 0;
    border-bottom-right-radius: 0;
  }

  .reply-send-more {
    margin-left: -1px;
    padding: 5px 6px;
    border-top-left-radius: 0;
    border-bottom-left-radius: 0;
  }

  .reply-send-more.open {
    background: var(--accent);
    color: var(--on-accent);
    border-color: var(--accent);
  }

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
