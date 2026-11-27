<script lang="ts">
  import MessageHeader from './MessageHeader.svelte';
  import EmailWebView from './EmailWebView.svelte';
  import PaneResizer from '$lib/components/layout/PaneResizer.svelte';
  import ReplyPane from '$lib/components/compose/ReplyPane.svelte';
  import DraftTabs from '$lib/components/compose/DraftTabs.svelte';
  import { messageStore } from '$lib/stores/messages.svelte';
  import { accountStore } from '$lib/stores/accounts.svelte';
  import { draftStore } from '$lib/stores/draft.svelte';
  import { settingsStore, type EmailTheme } from '$lib/stores/settings.svelte';
  import darkReaderScript from '$lib/dark-reader/inject.js?raw';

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

  // ── Email theme (System / Light / Dark, saved in settings) ──────────────────
  const darkMode = $derived(settingsStore.emailDark);

  const themeOptions: { value: EmailTheme; label: string }[] = [
    { value: 'app',    label: 'Match app theme' },
    { value: 'light',  label: 'Light (as sent)' },
    { value: 'dark',   label: 'Dark' },
  ];

  // ── Layout reset injected into every email ───────────────────────────────────
  // Image and table caps are plain defaults (no !important) so an email's own
  // sizing wins: logos are often `width:100%; max-width:48px`, and layouts
  // `width:100%; max-width:600px`.  Heights are left alone (spacer images
  // rely on their height attribute).
  const LAYOUT_RESET = [
    'html, body { max-width: 100% !important; overflow-x: hidden !important; }',
    'body { user-select: text !important; -webkit-user-select: text !important; }',
    'img  { max-width: 100%; }',
    'a    { overflow-wrap: break-word; }',
    'pre, code { white-space: pre-wrap; word-break: break-word; }',
    'table { max-width: 100%; }',
  ].join('\n');

  function sanitizeEmailHtml(html: string): string {
    return html
      .replace(/<script\b[^>]*>[\s\S]*?<\/scr\x69pt>/gi, '')
      .replace(/\s+on[a-z]+\s*=\s*(?:"[^"]*"|'[^']*'|`[^`]*`)/gi, '');
  }

  // Runs inside every email (see EmailWebView):
  //  - "ready" once the HTML is parsed, so the email shows before its images
  //    finish loading;
  //  - "hover" on pointer movement or wheel, so the app can give the frame
  //    keyboard focus (WebKitGTK only scrolls a focused frame), even when the
  //    frame appeared under a pointer that never "entered" it;
  //  - app shortcuts (Delete, Esc, Ctrl+Z, Ctrl+F) pressed while it has focus.
  const FRAME_BRIDGE = `(function () {
    function post(m) { parent.postMessage(m, '*'); }
    document.addEventListener('DOMContentLoaded', function () {
      setTimeout(function () { post({ tokushiReady: true }); }, 0);
    });
    var last = 0;
    function hover() {
      var now = Date.now();
      if (now - last > 400) { last = now; post({ tokushiHover: true }); }
    }
    document.addEventListener('mousemove', hover, true);
    document.addEventListener('wheel', hover, { capture: true, passive: true });
    document.addEventListener('keydown', function (e) {
      var k = (e.key || '').toLowerCase(), mod = e.ctrlKey || e.metaKey;
      var app = e.key === 'Delete' || e.key === 'Escape'
        || (mod && !e.shiftKey && !e.altKey && (k === 'z' || k === 'f'));
      if (!app) return;
      e.preventDefault();
      post({ tokushiKey: { key: e.key, ctrlKey: e.ctrlKey, metaKey: e.metaKey } });
    }, true);
  })();`;

  function script(id: string, code: string): string {
    return `<scr\x69pt id="${id}">${code}<\/scr\x69pt>`;
  }

  function headInject(dark: boolean): string {
    if (dark) {
      return [
        '<meta name="color-scheme" content="dark">',
        `<style id="__tokushi_reset">${LAYOUT_RESET}</style>`,
        '<style id="__tokushi_dark_base">',
        '  html, body { background: #1a1c1e !important; color: #e8e3dc !important; }',
        '</style>',
        script('__tokushi_dark_reader', darkReaderScript),
        script('__tokushi_bridge', FRAME_BRIDGE),
      ].join('\n');
    } else {
      return [
        '<meta name="color-scheme" content="light only">',
        '<style id="__tokushi_reset">',
        `  :root { color-scheme: light !important; }`,
        LAYOUT_RESET,
        '</style>',
        script('__tokushi_bridge', FRAME_BRIDGE),
      ].join('\n');
    }
  }

  function preprocessHtml(raw: string, dark: boolean): string {
    // Emails never get to run their own scripts (only ours are injected).
    const clean = sanitizeEmailHtml(raw);
    const inject = headInject(dark);
    if (/<head(\s[^>]*)?>/.test(clean)) {
      return clean.replace(/<head(\s[^>]*)?>/i, (m) => m + inject);
    }
    if (/<html(\s[^>]*)?>/.test(clean)) {
      return clean.replace(/<html(\s[^>]*)?>/i, (m) => m + '<head>' + inject + '</head>');
    }
    return '<html><head>' + inject + '</head><body>' + clean + '</body></html>';
  }

  function applyCidMap(html: string, images: Record<string, string>): string {
    if (Object.keys(images).length === 0) return html;
    return html.replace(/\bcid:([^\s"')\]>]+)/gi, (_match, id) => {
      return images[id.toLowerCase()] ?? _match;
    });
  }

  const selectedHtml = $derived.by(() => {
    const body   = messageStore.selectedBody;
    const images = messageStore.selectedImages;
    if (!body) return null;
    const dark = darkMode;
    if (body.html != null && body.html.length > 0) {
      return preprocessHtml(applyCidMap(body.html, images), dark);
    }
    if (body.text != null) {
      const trimmed = body.text.trim();
      if (trimmed.length === 0) {
        return preprocessHtml(
          '<html><body style="font-family:system-ui;padding:20px;color:#888;font-size:14px">(No content)</body></html>',
          dark
        );
      }
      const escaped = trimmed
        .replace(/&/g, '&amp;')
        .replace(/</g, '&lt;')
        .replace(/>/g, '&gt;')
        .replace(/\n/g, '<br>');
      return preprocessHtml(
        '<html><body style="font-family:system-ui;padding:20px;line-height:1.6;color:#1a1a1a">' + escaped + '</body></html>',
        dark
      );
    }
    return null;
  });

  // ── Reply / draft handler ─────────────────────────────────────────────────────
  function openReply() {
    const msg  = messageStore.selectedMessage;
    const body = messageStore.selectedBody;
    if (!msg || !accountStore.activeAccountId) return;
    // openReply already restores an existing draft if one exists for this message.
    draftStore.openReply(
      accountStore.activeAccountId,
      msg,
      body?.html != null,
      msg.internet_message_id,
    );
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
      <div class="multi-actions">
        <button class="toolbar-btn" onclick={() => messageStore.setReadMany([...messageStore.selection], true)}>
          Mark as read
        </button>
        <button class="toolbar-btn" onclick={() => messageStore.setReadMany([...messageStore.selection], false)}>
          Mark as unread
        </button>
        <button class="toolbar-btn toolbar-btn-delete" onclick={() => messageStore.removeSelected()} title="Delete (Del)">
          <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
            <path d="M3 6h18"/>
            <path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6"/>
            <path d="M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/>
          </svg>
          <span>Delete</span>
        </button>
      </div>
      <button class="multi-clear" onclick={() => messageStore.collapseSelection()}>Clear selection (Esc)</button>
    </div>
  {:else if messageStore.selectedMessage}
    <MessageHeader message={messageStore.selectedMessage} />

    <!-- Viewer toolbar -->
    <div class="viewer-toolbar">
      <!-- Left group: reply button -->
      <div class="toolbar-left">
        <button
          class="toolbar-btn"
          class:toolbar-btn-draft={draftForThisMessage !== null}
          onclick={openReply}
          title={draftForThisMessage ? 'Continue your draft reply' : 'Reply to this message'}
        >
          <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
            <polyline points="9 17 4 12 9 7"/>
            <path d="M20 18v-2a4 4 0 0 0-4-4H4"/>
          </svg>
          <span>{draftForThisMessage ? 'Edit Draft' : 'Reply'}</span>
        </button>
      </div>

      <!-- Right group: delete + dark/light toggle -->
      <div class="toolbar-right">
        <button
          class="toolbar-btn toolbar-btn-delete"
          onclick={() => messageStore.selectedId !== null && messageStore.remove(messageStore.selectedId)}
          title="Delete (Del)"
        >
          <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
            <path d="M3 6h18"/>
            <path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6"/>
            <path d="M8 6V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"/>
          </svg>
          <span>Delete</span>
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

    <!-- Email view area — hidden in fullscreen compose mode -->
    <div
      class="email-view-area"
      style={draftStore.composeOpen && draftStore.composeFullscreen ? 'display:none' : ''}
    >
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
        <EmailWebView html={selectedHtml ?? ''} {darkMode} />
      {/if}
    </div>

    <!-- ── Inline draft preview ──────────────────────────────────────────────── -->
    <!-- Shown when a draft reply exists for this message but the editor is closed. -->
    {#if draftForThisMessage && !composeOpenForThisMessage && !(draftStore.composeOpen && draftStore.composeFullscreen)}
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

    <!-- Vertical drag handle + compose pane (split or fullscreen) -->
    {#if draftStore.composeOpen && draftStore.activeDraft}
      {#if !draftStore.composeFullscreen}
        <PaneResizer direction="vertical" onDrag={(d) => draftStore.resizeCompose(d)} />
        <div class="reply-pane-slot" style="height:{draftStore.composeHeight}px">
          <!-- {#key} forces the ReplyPane (and Tiptap editor) to remount when
               the active draft changes, so initialHtml is correctly applied. -->
          {#key draftStore.activeDraftId}
            <ReplyPane draft={draftStore.activeDraft} />
          {/key}
        </div>
      {:else}
        <div class="reply-pane-slot" style="flex:1 1 auto">
          {#key draftStore.activeDraftId}
            <ReplyPane draft={draftStore.activeDraft} />
          {/key}
        </div>
      {/if}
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

  <!-- Draft tabs: visible whenever there are any drafts in the store -->
  {#if draftStore.drafts.length > 0}
    <DraftTabs />
  {/if}
</div>

<style>
  .viewer-toolbar {
    display: flex;
    justify-content: space-between;
    align-items: center;
    padding: 3px 8px;
    border-bottom: 1px solid var(--border-subtle);
    min-height: 28px;
    flex-shrink: 0;
  }

  .toolbar-left,
  .toolbar-right {
    display: flex;
    align-items: center;
    gap: 4px;
  }

  .toolbar-btn {
    display: flex;
    align-items: center;
    gap: 5px;
    padding: 3px 8px;
    border: 1px solid var(--border-subtle);
    border-radius: 4px;
    background: transparent;
    color: var(--text-secondary);
    font-size: var(--text-xs);
    cursor: pointer;
    line-height: 1;
    transition: background 0.1s, color 0.1s;
  }

  .toolbar-btn:hover {
    background: var(--bg-hover, var(--bg-overlay));
    color: var(--text-primary);
  }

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

  .multi-actions {
    display: flex;
    gap: 6px;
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

  .toolbar-btn-delete:hover {
    color: var(--color-error, #d4614e);
  }

  .toolbar-btn-draft {
    color: var(--accent);
    border-color: var(--accent-border);
    background: var(--accent-dim);
  }
  .toolbar-btn-draft:hover {
    background: var(--accent);
    color: var(--on-accent);
    border-color: var(--accent);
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
