<script lang="ts">
  import { untrack } from 'svelte';
  import MessageHeader from './MessageHeader.svelte';
  import EmailWebView from './EmailWebView.svelte';
  import AttachmentBar from './AttachmentBar.svelte';
  import PaneResizer from '$lib/components/layout/PaneResizer.svelte';
  import ReplyPane from '$lib/components/compose/ReplyPane.svelte';
  import MessageActionBar from './MessageActionBar.svelte';
  import InviteBar from './InviteBar.svelte';
  import TranslateBar from './TranslateBar.svelte';
  import Icon from '$lib/components/ui/Icon.svelte';
  import SelectionActions from './SelectionActions.svelte';
  import { uiStore } from '$lib/stores/ui.svelte';
  import { adjacentRow, backToList, openAdjacent } from '$lib/readingView';
  import DraftTabs from '$lib/components/compose/DraftTabs.svelte';
  import { messageStore } from '$lib/stores/messages.svelte';
  import { folderStore } from '$lib/stores/folders.svelte';
  import { draftStore } from '$lib/stores/draft.svelte';
  import { outboxStore } from '$lib/stores/outbox.svelte';
  import { translateStore } from '$lib/stores/translate.svelte';
  import { emailFind } from '$lib/stores/emailFind.svelte';
  import { settingsStore, type EmailTheme } from '$lib/stores/settings.svelte';
  import { emailDocument } from '$lib/emailHtml';
  import { openDraft } from '$lib/draftActions';
  import type { Draft } from '$lib/stores/draft.svelte';
  import type { MessageSummary } from '$lib/api';

  // ── Full-pane new-email compose ───────────────────────────────────────────────
  /** True when the active draft is a brand-new email (not a reply). */
  const isNewEmailCompose = $derived(
    draftStore.composeOpen && draftStore.activeDraft?.replyToId === null
  );

  // ── Draft for the currently viewed message ────────────────────────────────────
  /** The local draft that is a reply to the selected message (if any). */
  const draftForThisMessage = $derived(
    messageStore.selectedId !== null
      ? (draftStore.drafts.find(d => d.replyToId === messageStore.selectedId) ?? null)
      : null
  );

  /** True when the compose pane is open AND it's editing the draft for THIS message. */
  const composeOpenForThisMessage = $derived(
    draftForThisMessage !== null
    && draftStore.activeDraftId === draftForThisMessage.id
  );

  /** Replying to the open message over the whole pane (no message view). */
  const replyFullPane = $derived(composeOpenForThisMessage && draftStore.composeFullscreen);

  // ── Email theme (System / Light / Dark, saved in settings) ──────────────────
  const darkMode = $derived(settingsStore.emailDark);

  const themeOptions: { value: EmailTheme; label: string }[] = [
    { value: 'app',    label: 'Match app theme' },
    { value: 'light',  label: 'Light (as sent)' },
    { value: 'dark',   label: 'Dark' },
  ];

  /** Remote images (and CSS, fonts) load only when allowed: they tell the sender you opened it. */
  const remoteAllowed = $derived(messageStore.remoteAllowed(messageStore.selectedMessage));
  /** The translation, when the message was translated (and not switched back); its own
   *  derived so translation progress doesn't rebuild (and blank) the frame. */
  const shownBody = $derived(translateStore.bodyFor(messageStore.selectedId) ?? messageStore.selectedBody);
  const selectedFrame = $derived.by(() => {
    const body = shownBody;
    return body
      ? emailDocument(body, messageStore.selectedImages, { dark: darkMode, remoteContent: remoteAllowed, palette: settingsStore.emailPalette })
      : null;
  });

  // ── Another language: offer to translate (or translate, if set to) ─────────
  $effect(() => {
    const id = messageStore.selectedId;
    const body = messageStore.selectedBody;
    if (id !== null && body && !messageStore.bodyLoading) untrack(() => translateStore.check(id, body));
  });

  // ── Reply / draft handler ─────────────────────────────────────────────────────
  // ── "You replied on ..." ─────────────────────────────────────────────────────
  /** The reply (or forward) you sent to the open message, if any. */
  const yourReply = $derived(
    messageStore.selectedMessage ? messageStore.replyOf(messageStore.selectedMessage) : undefined
  );

  function replyLabel(reply: MessageSummary): string {
    const when = new Date(reply.date).toLocaleString([], {
      weekday: 'short', month: 'numeric', day: 'numeric', year: 'numeric', hour: 'numeric', minute: '2-digit',
    });
    const forwarded = /^\s*(fw|fwd)\s*:/i.test(reply.subject);
    return `You ${forwarded ? 'forwarded' : 'replied to'} this message on ${when}.`;
  }

  // ── A draft in this conversation saved on another device or app ─────────────
  /** The newest, unless a draft written here already shows for this message. */
  const otherDrafts = $derived.by(() => {
    const m = messageStore.selectedMessage;
    if (!m || draftForThisMessage || folderStore.findSpecial(m.account_id, 'Drafts')?.id === m.folder_id) return [];
    return messageStore.draftsOf(m);
  });

  // ── Your drafts here in this conversation, when not the one open ────────────
  /** Local replies and forwards to this conversation's messages, newest first. */
  const localDrafts = $derived.by((): Draft[] => {
    const m = messageStore.selectedMessage;
    if (!m) return [];
    return draftStore.draftsIn(messageStore.threadOf(m) ?? [m]).filter(d => d.id !== draftStore.activeDraftId);
  });

  /**
   * One bar for the conversation's drafts (written here or saved
   * elsewhere), newest first.  Not while the list shows the conversation
   * open, where each draft has its row.
   */
  const conversationDrafts = $derived.by(() => {
    const m = messageStore.selectedMessage;
    if (!m || (!uiStore.listOnly && !uiStore.listCollapsed && messageStore.isExpanded(m))) return [];
    return [
      ...localDrafts.map(d => ({ when: d.savedAt, elsewhere: false, open: () => openDraft(d) })),
      ...otherDrafts.map(d => ({ when: Date.parse(d.date), elsewhere: true, open: () => draftStore.editServerDraft(d) })),
    ].sort((a, b) => (b.when ?? Date.now()) - (a.when ?? Date.now()));
  });

  function draftsLabel(drafts: { when: number | null }[]): string {
    const saved = drafts[0].when;
    const when = saved ? new Date(saved).toLocaleString([], { weekday: 'short', month: 'numeric', day: 'numeric', hour: 'numeric', minute: '2-digit' }) : null;
    if (drafts.length === 1) return when ? `An unsent draft in this conversation, saved ${when}.` : 'An unsent draft in this conversation.';
    return `${drafts.length} unsent drafts in this conversation${when ? `, the latest saved ${when}` : ''}.`;
  }

  /** Open your reply, with its conversation expanded so it shows in the list. */
  function viewReply(reply: MessageSummary) {
    if (reply.conversation_id && !messageStore.isExpanded(reply)) messageStore.toggleExpanded(reply);
    messageStore.select(reply.id);
  }

  // ── Collapse draft to tab when navigating to a different message ─────────────
  // If an active draft exists and the user selects a different email
  // (one this draft is not a reply to), background the draft silently.
  $effect(() => {
    const id     = messageStore.selectedId;
    const active = draftStore.activeDraft;
    // Only auto-background reply drafts when navigating away from their message.
    // New-email drafts (replyToId === null) are never backgrounded automatically.
    if (id !== null && active && active.replyToId !== null && active.replyToId !== id) {
      draftStore.backgroundActive();
    }
  });
</script>

<div style="display:flex;flex-direction:column;height:100%;overflow:hidden">
  <!-- Reading pane set to Fill: the message is open over the list. -->
  {#if uiStore.listOnly && !isNewEmailCompose && !messageStore.multiSelected && messageStore.selectedMessage}
    {@const previous = adjacentRow(-1)}
    {@const next = adjacentRow(1)}
    <div class="reading-bar">
      <button
        type="button"
        class="reading-btn"
        title={uiStore.sidebarCollapsed ? 'Show sidebar' : 'Hide sidebar'}
        aria-label={uiStore.sidebarCollapsed ? 'Show sidebar' : 'Hide sidebar'}
        onclick={() => uiStore.toggleSidebar()}
      >
        <Icon name="panelLeft" size={15} />
      </button>
      <button type="button" class="reading-back" title="Back to the list (Esc)" onclick={backToList}>
        <Icon name="chevronLeft" size={14} />
        <span>{messageStore.searching ? 'Search results' : folderStore.activeFolderName}</span>
      </button>
      <div class="reading-nav">
        <button type="button" class="reading-btn" title="Previous message (Ctrl+,)" aria-label="Previous message" disabled={previous === null} onclick={() => openAdjacent(-1)}>
          <Icon name="arrowUp" size={14} />
        </button>
        <button type="button" class="reading-btn" title="Next message (Ctrl+.)" aria-label="Next message" disabled={next === null} onclick={() => openAdjacent(1)}>
          <Icon name="arrowDown" size={14} />
        </button>
      </div>
    </div>
  {/if}
  {#if isNewEmailCompose}
    <!-- Full-pane new email compose — message viewer is hidden entirely -->
    <div style="flex:1;overflow:hidden;display:flex;flex-direction:column;min-height:0">
      {#key draftStore.activeDraftId}
        <ReplyPane draft={draftStore.activeDraft!} />
      {/key}
    </div>
  {:else if messageStore.multiSelected}
    <!-- Several rows selected (Ctrl/Shift-click): bulk actions -->
    <div class="multi-select">
      <svg width="30" height="30" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round">
        <rect x="3" y="7" width="15" height="13" rx="2"/>
        <path d="M7 4h12a2 2 0 0 1 2 2v10"/>
      </svg>
      <div class="multi-count">{messageStore.selection.size} messages selected</div>
      <SelectionActions />
      <button class="multi-clear" onclick={() => messageStore.collapseSelection()}>Clear selection (Esc)</button>
    </div>
  {:else if replyFullPane && draftStore.activeDraft}
    <!-- Replying over the whole pane (as in Outlook); the original is quoted under the editor -->
    <div style="flex:1;overflow:hidden;display:flex;flex-direction:column;min-height:0">
      {#key draftStore.activeDraftId}
        <ReplyPane draft={draftStore.activeDraft} />
      {/key}
    </div>
  {:else if messageStore.selectedMessage}
    <!-- The email's part of the pane (not the reply under it): Ctrl+F with
         the focus here finds in the email.  Lays out as if it weren't here. -->
    <div class="email-pane" data-email-pane>
    <MessageHeader message={messageStore.selectedMessage} />

    <!-- Viewer toolbar: message actions (customisable) and the email theme -->
    <div class="viewer-toolbar">
      <MessageActionBar message={messageStore.selectedMessage} />

      <div class="toolbar-right">
        <button
          type="button"
          class="find-open"
          class:active={emailFind.open}
          title="Find in this email (Ctrl+F)"
          aria-label="Find in this email"
          onclick={() => emailFind.show()}
        >
          <Icon name="search" size={13} />
        </button>
        <div class="theme-switch" role="radiogroup" aria-label="Email theme">
          {#each themeOptions as opt}
            <button
              class="theme-opt"
              class:active={settingsStore.general.emailTheme === opt.value}
              role="radio"
              aria-checked={settingsStore.general.emailTheme === opt.value}
              title={opt.label}
              onclick={() => settingsStore.setGeneral({ emailTheme: opt.value })}
            >
              {#if opt.value === 'app'}
                <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
                  <circle cx="12" cy="12" r="9"/>
                  <path d="M12 3a9 9 0 0 1 0 18z" fill="currentColor"/>
                </svg>
              {:else if opt.value === 'light'}
                <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round">
                  <circle cx="12" cy="12" r="4"/>
                  <path d="M12 2v2M12 20v2M4.93 4.93l1.41 1.41M17.66 17.66l1.41 1.41M2 12h2M20 12h2M4.93 19.07l1.41-1.41M17.66 6.34l1.41-1.41"/>
                </svg>
              {:else}
                <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
                  <path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z"/>
                </svg>
              {/if}
            </button>
          {/each}
        </div>
      </div>
    </div>

    <InviteBar message={messageStore.selectedMessage} />

    {#if messageStore.selectedBody && !messageStore.bodyLoading}
      <TranslateBar messageId={messageStore.selectedMessage.id} body={messageStore.selectedBody} />
    {/if}

    <!-- Only when there are images you'd see; fonts, stylesheets and tracking pixels stay blocked quietly. -->
    {#if selectedFrame?.remoteImages && !remoteAllowed && !messageStore.bodyLoading}
      {@const msg = messageStore.selectedMessage}
      <div class="images-bar">
        <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
          <rect width="18" height="18" x="3" y="3" rx="2" ry="2"/><circle cx="9" cy="9" r="2"/><path d="m21 15-3.086-3.086a2 2 0 0 0-2.828 0L6 21"/>
        </svg>
        <span>Images from the internet are hidden, so the sender can't tell you opened this.</span>
        <button class="images-btn" onclick={() => messageStore.imagesShown.add(msg.id)}>Show images</button>
        {#if msg.from_address}
          <button class="images-btn" onclick={() => messageStore.trustSender(msg)} title="Always show images in emails from {msg.from_address}">
            Always from sender
          </button>
        {/if}
      </div>
    {/if}

    {#if yourReply}
      {@const reply = yourReply}
      <div class="replied-bar">
        <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
          <polyline points="9 17 4 12 9 7"/>
          <path d="M20 18v-2a4 4 0 0 0-4-4H4"/>
        </svg>
        <span>{replyLabel(reply)}</span>
        <button class="replied-view" onclick={() => viewReply(reply)}>View reply</button>
      </div>
    {/if}

    {#if conversationDrafts.length > 0}
      {@const drafts = conversationDrafts}
      <div class="replied-bar" title={drafts[0].elsewhere ? 'Saved on another device or in another app' : undefined}>
        <Icon name="draft" size={13} />
        <span>{draftsLabel(drafts)}</span>
        <button class="replied-view" onclick={drafts[0].open}>Open draft</button>
      </div>
    {/if}

    {#if messageStore.selectedAttachments.length > 0}
      {#key messageStore.selectedMessage.id}
        <AttachmentBar
          messageId={messageStore.selectedMessage.id}
          accountId={messageStore.selectedMessage.account_id}
          files={messageStore.selectedAttachments}
          blocked={settingsStore.general.blockAttachments}
        />
      {/key}
    {/if}

    <!-- Email view area — hidden in fullscreen compose mode -->
    <div class="email-view-area">
      {#if messageStore.bodyLoading}
        <div class="empty-state">
          <div class="skeleton" style="width:200px;height:12px"></div>
        </div>
      {:else if messageStore.bodyError}
        <div class="empty-state" style="flex:1">
          <span style="font-size:var(--text-xs);color:var(--color-error);padding:20px;text-align:center;max-width:360px">
            {messageStore.bodyError}
          </span>
        </div>
      {:else}
        <EmailWebView html={selectedFrame?.html ?? ''} {darkMode} darkBg={settingsStore.emailPalette.bg} accountId={messageStore.selectedMessage?.account_id} findable />
      {/if}
    </div>

    <!-- ── Inline draft preview ──────────────────────────────────────────────── -->
    <!-- Shown when a draft reply exists for this message but the editor is closed. -->
    {#if draftForThisMessage && !composeOpenForThisMessage}
      {@const d = draftForThisMessage}
      <div class="draft-inline-preview">
        <div class="draft-inline-header">
          <!-- Pencil / draft icon -->
          <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" style="flex-shrink:0;opacity:0.7">
            <path d="M11 4H4a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-7"/>
            <path d="M18.5 2.5a2.121 2.121 0 0 1 3 3L12 15l-4 1 1-4 9.5-9.5z"/>
          </svg>
          <span class="draft-inline-badge">Draft</span>
          <span class="draft-inline-subject">{d.subject || '(no subject)'}</span>
          {#if d.isDirty}
            <span class="draft-saving-indicator">Saving…</span>
          {:else if d.savedAt}
            <span class="draft-saving-indicator">Saved</span>
          {/if}
          <div style="flex:1"></div>
          <button
            class="draft-inline-btn draft-inline-discard"
            onclick={() => draftStore.requestClose(d.id)}
            title="Discard this draft"
          >Discard</button>
          <button
            class="draft-inline-btn draft-inline-edit"
            onclick={() => draftStore.restoreDraft(d.id)}
            title="Open draft in editor"
          >
            Edit Draft
          </button>
        </div>
        {#if d.bodyText.trim()}
          <p class="draft-inline-body">
            {d.bodyText.length > 240 ? d.bodyText.slice(0, 240) + '…' : d.bodyText}
          </p>
        {:else}
          <p class="draft-inline-body draft-inline-empty">(empty draft — click Edit Draft to start writing)</p>
        {/if}
      </div>
    {/if}
    </div>

    <!-- Vertical drag handle + compose pane under the message (split view) -->
    {#if draftStore.composeOpen && draftStore.activeDraft}
      <PaneResizer direction="vertical" onDrag={(d) => draftStore.resizeCompose(d)} />
      <div class="reply-pane-slot" style="height:{draftStore.composeHeight}px">
        <!-- {#key} forces the ReplyPane (and Tiptap editor) to remount when
             the active draft changes, so initialHtml is correctly applied. -->
        {#key draftStore.activeDraftId}
          <ReplyPane draft={draftStore.activeDraft} />
        {/key}
      </div>
    {/if}

  {:else}
    <div class="empty-state" style="flex:1">
      <svg width="40" height="40" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1" style="opacity:0.18">
        <rect x="2" y="4" width="20" height="16" rx="2"/>
        <path d="m22 7-8.97 5.7a1.94 1.94 0 0 1-2.06 0L2 7"/>
      </svg>
      <span style="margin-top:4px">Select a message</span>
    </div>
  {/if}

  <!-- Draft tabs: visible whenever there are drafts or scheduled mail -->
  {#if draftStore.trayDrafts.length > 0 || outboxStore.scheduled.length > 0}
    <DraftTabs />
  {/if}
</div>

<style>
  .reading-bar {
    display: flex;
    align-items: center;
    gap: 6px;
    min-height: 48px;
    padding: 8px 10px 8px 8px;
    border-bottom: 1px solid var(--border-subtle);
    background: var(--bg-surface);
    flex-shrink: 0;
  }

  .reading-back {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    min-width: 0;
    padding: 4px 8px 4px 4px;
    border: none;
    border-radius: 5px;
    background: none;
    color: var(--text-primary);
    font: inherit;
    font-size: var(--text-sm);
    font-weight: var(--weight-semibold);
    cursor: pointer;
  }

  .reading-back span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .reading-back:hover { background: var(--bg-overlay); }

  .reading-nav {
    display: flex;
    gap: 2px;
    margin-left: auto;
  }

  .reading-btn {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 28px;
    height: 28px;
    padding: 0;
    border: none;
    border-radius: 5px;
    background: none;
    color: var(--text-secondary);
    cursor: pointer;
  }

  .reading-btn:hover:not(:disabled) {
    background: var(--bg-overlay);
    color: var(--text-primary);
  }

  .reading-btn:disabled {
    opacity: 0.35;
    cursor: default;
  }

  .images-bar {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 5px 12px;
    border-bottom: 1px solid var(--border-subtle);
    background: var(--bg-overlay);
    color: var(--text-secondary);
    font-size: var(--text-xs);
    flex-shrink: 0;
  }

  .images-bar svg { color: var(--text-tertiary); flex-shrink: 0; }

  .images-bar span { flex: 1; min-width: 0; }

  .images-btn {
    border: 1px solid var(--border-muted);
    border-radius: 4px;
    padding: 2px 8px;
    background: none;
    color: var(--text-primary);
    font: inherit;
    cursor: pointer;
    white-space: nowrap;
  }

  .images-btn:hover { background: var(--accent-dim); border-color: var(--accent-border); }

  .replied-bar {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 12px;
    border-bottom: 1px solid var(--border-subtle);
    background: var(--accent-dim);
    color: var(--text-secondary);
    font-size: var(--text-xs);
    flex-shrink: 0;
  }

  .replied-bar svg { color: var(--accent); flex-shrink: 0; }

  .replied-bar span { flex: 1; min-width: 0; }

  .replied-view {
    border: 1px solid var(--accent-border);
    border-radius: 4px;
    padding: 2px 8px;
    background: none;
    color: var(--accent);
    font: inherit;
    font-weight: var(--weight-medium);
    cursor: pointer;
    white-space: nowrap;
  }

  .replied-view:hover { background: var(--accent); color: var(--on-accent); }

  .viewer-toolbar {
    display: flex;
    justify-content: space-between;
    align-items: center;
    padding: 3px 8px;
    border-bottom: 1px solid var(--border-subtle);
    min-height: 28px;
    flex-shrink: 0;
  }

  .toolbar-right {
    display: flex;
    align-items: center;
    gap: 4px;
    flex-shrink: 0;
  }

  .email-pane { display: contents; }

  .find-open {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 26px;
    height: 23px;
    padding: 0;
    border: 1px solid transparent;
    border-radius: 4px;
    background: none;
    color: var(--text-secondary);
    cursor: pointer;
    transition: background 80ms, color 80ms, border-color 80ms;
  }

  .find-open:hover {
    background: var(--bg-overlay);
    border-color: var(--border-subtle);
    color: var(--text-primary);
  }

  .find-open.active { color: var(--accent); }

  .email-view-area {
    flex: 1 1 auto;
    min-height: 0;
    overflow: hidden;
    display: flex;
    flex-direction: column;
  }

  .reply-pane-slot {
    flex-shrink: 0;
    overflow: hidden;
    display: flex;
    flex-direction: column;
    min-height: 0;
  }

  /* ── Toolbar draft state ── */
  .multi-select {
    flex: 1;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 12px;
    padding: 72px 20px 20px;
    color: var(--text-tertiary);
  }

  .multi-count {
    font-size: var(--text-md);
    font-weight: var(--weight-semibold);
    color: var(--text-primary);
  }

  .multi-clear {
    border: none;
    background: none;
    color: var(--text-tertiary);
    font: inherit;
    font-size: var(--text-xs);
    cursor: pointer;
  }

  .multi-clear:hover {
    color: var(--text-primary);
    text-decoration: underline;
  }

  .theme-switch {
    display: flex;
    border: 1px solid var(--border-subtle);
    border-radius: 4px;
    overflow: hidden;
  }

  .theme-opt {
    display: flex;
    align-items: center;
    padding: 3px 7px;
    border: none;
    background: transparent;
    color: var(--text-tertiary);
    cursor: pointer;
    line-height: 1;
    transition: background 0.1s, color 0.1s;
  }

  .theme-opt + .theme-opt {
    border-left: 1px solid var(--border-subtle);
  }

  .theme-opt:hover {
    background: var(--bg-hover, var(--bg-overlay));
    color: var(--text-primary);
  }

  .theme-opt.active {
    background: var(--accent-dim);
    color: var(--accent);
  }


  /* ── Inline draft preview (conversation view) ── */
  .draft-inline-preview {
    flex-shrink: 0;
    border-top: 2px solid var(--accent-border);
    background: var(--accent-dim);
    padding: 8px 14px 10px;
    overflow: hidden;
  }

  .draft-inline-header {
    display: flex;
    align-items: center;
    gap: 6px;
    margin-bottom: 5px;
    min-width: 0;
  }

  .draft-inline-badge {
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
    color: var(--accent);
    background: var(--bg-elevated);
    border: 1px solid var(--accent-border);
    border-radius: 3px;
    padding: 1px 6px;
    flex-shrink: 0;
    letter-spacing: var(--tracking-wide);
  }

  .draft-inline-subject {
    font-size: var(--text-xs);
    color: var(--text-secondary);
    font-style: italic;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    min-width: 0;
  }

  .draft-saving-indicator {
    font-size: var(--text-xs);
    color: var(--text-tertiary);
    opacity: 0.75;
    font-style: italic;
    flex-shrink: 0;
  }

  .draft-inline-btn {
    padding: 3px 10px;
    border-radius: 4px;
    font-size: var(--text-xs);
    font-family: var(--font-sans);
    cursor: pointer;
    flex-shrink: 0;
    transition: background 80ms, color 80ms, border-color 80ms;
    line-height: 1.4;
  }

  .draft-inline-discard {
    border: 1px solid var(--border-subtle);
    background: transparent;
    color: var(--text-tertiary);
  }
  .draft-inline-discard:hover {
    background: var(--bg-overlay);
    color: var(--text-secondary);
    border-color: var(--border-muted);
  }

  .draft-inline-edit {
    border: 1px solid var(--accent-border);
    background: var(--bg-elevated);
    color: var(--accent);
  }
  .draft-inline-edit:hover {
    background: var(--accent);
    color: var(--on-accent);
    border-color: var(--accent);
  }

  .draft-inline-body {
    margin: 0;
    font-size: var(--text-xs);
    color: var(--text-secondary);
    line-height: 1.55;
    white-space: pre-wrap;
    word-break: break-word;
    overflow: hidden;
    display: -webkit-box;
    -webkit-line-clamp: 3;
    line-clamp: 3;
    -webkit-box-orient: vertical;
  }

  .draft-inline-body.draft-inline-empty {
    color: var(--text-tertiary);
    font-style: italic;
  }
</style>
