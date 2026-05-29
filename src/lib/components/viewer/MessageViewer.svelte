<script lang="ts">
  import MessageHeader from './MessageHeader.svelte';
  import EmailWebView from './EmailWebView.svelte';
  import PaneResizer from '$lib/components/layout/PaneResizer.svelte';
  import ReplyPane from '$lib/components/compose/ReplyPane.svelte';
  import { messageStore } from '$lib/stores/messages.svelte';
  import { replyStore } from '$lib/stores/reply.svelte';
  import darkReaderScript from '$lib/dark-reader/inject.js?raw';

  // ── Dark / light mode toggle ─────────────────────────────────────────────────
  let darkMode = $state(false);

  // ── Layout reset injected into every email ───────────────────────────────────
  const LAYOUT_RESET = [
    'html, body { max-width: 100% !important; overflow-x: hidden !important; }',
    'body { user-select: text !important; -webkit-user-select: text !important; }',
    'img  { max-width: 100% !important; height: auto !important; display: inline-block; }',
    'a    { word-break: break-all; }',
    'pre, code { white-space: pre-wrap; word-break: break-word; }',
    'table { max-width: 100% !important; }',
  ].join('\n');

  // Sanitise email HTML: strip script elements and inline event handlers before
  // we inject our own dark-reader script and enable allow-scripts on the iframe.
  function sanitizeEmailHtml(html: string): string {
    return html
      .replace(/<script\b[^>]*>[\s\S]*?<\/scr\x69pt>/gi, '')   // strip email scripts
      .replace(/\s+on[a-z]+\s*=\s*(?:"[^"]*"|'[^']*'|`[^`]*`)/gi, '');  // strip event handlers
  }

  // ── Head injection helpers ───────────────────────────────────────────────────

  function headInject(dark: boolean): string {
    if (dark) {
      const scriptOpen  = '<scr\x69pt id="__tokushi_dark_reader">';
      const scriptClose = '<\/scr\x69pt>';
      return [
        '<meta name="color-scheme" content="dark">',
        `<style id="__tokushi_reset">${LAYOUT_RESET}</style>`,
        '<style id="__tokushi_dark_base">',
        '  html, body { background: #1a1c1e !important; color: #e8e3dc !important; }',
        '</style>',
        scriptOpen + darkReaderScript + scriptClose,
      ].join('\n');
    } else {
      return [
        '<meta name="color-scheme" content="light only">',
        '<style id="__tokushi_reset">',
        `  :root { color-scheme: light !important; }`,
        LAYOUT_RESET,
        '</style>',
      ].join('\n');
    }
  }

  function preprocessHtml(raw: string, dark: boolean): string {
    const clean = dark ? sanitizeEmailHtml(raw) : raw;
    const inject = headInject(dark);
    if (/<head(\s[^>]*)?>/.test(clean)) {
      return clean.replace(/<head(\s[^>]*)?>/i, (m) => m + inject);
    }
    if (/<html(\s[^>]*)?>/.test(clean)) {
      return clean.replace(/<html(\s[^>]*)?>/i, (m) => m + '<head>' + inject + '</head>');
    }
    return '<html><head>' + inject + '</head><body>' + clean + '</body></html>';
  }

  // ── CID image substitution ───────────────────────────────────────────────────
  function applyCidMap(html: string, images: Record<string, string>): string {
    if (Object.keys(images).length === 0) return html;
    return html.replace(/\bcid:([^\s"')\]>]+)/gi, (_match, id) => {
      return images[id.toLowerCase()] ?? _match;
    });
  }

  // ── Derived HTML ─────────────────────────────────────────────────────────────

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

  // ── Reply handler ─────────────────────────────────────────────────────────────

  function openReply() {
    const msg  = messageStore.selectedMessage;
    const body = messageStore.selectedBody;
    if (!msg) return;
    replyStore.openReply(
      msg.from_address,
      msg.subject,
      body?.html != null,   // isHtmlCapable
      null,                 // in_reply_to (Message-ID not yet tracked)
    );
  }
</script>

<div style="display:flex;flex-direction:column;height:100%;overflow:hidden">
  {#if messageStore.selectedMessage}
    <MessageHeader message={messageStore.selectedMessage} />

    <!-- Viewer toolbar -->
    <div class="viewer-toolbar">
      <!-- Left group: reply button -->
      <div class="toolbar-left">
        <button
          class="toolbar-btn"
          onclick={openReply}
          title="Reply to this message"
        >
          <!-- Reply icon (curved arrow) -->
          <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
            <polyline points="9 17 4 12 9 7"/>
            <path d="M20 18v-2a4 4 0 0 0-4-4H4"/>
          </svg>
          <span>Reply</span>
        </button>
      </div>

      <!-- Right group: dark/light toggle -->
      <div class="toolbar-right">
        <button
          class="toolbar-btn"
          onclick={() => darkMode = !darkMode}
          title={darkMode ? 'Switch to light mode (as sent)' : 'Switch to dark mode'}
        >
          {#if darkMode}
            <!-- Sun icon -->
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
              <circle cx="12" cy="12" r="5"/>
              <line x1="12" y1="1"  x2="12" y2="3"/>
              <line x1="12" y1="21" x2="12" y2="23"/>
              <line x1="4.22" y1="4.22"  x2="5.64" y2="5.64"/>
              <line x1="18.36" y1="18.36" x2="19.78" y2="19.78"/>
              <line x1="1"  y1="12" x2="3"  y2="12"/>
              <line x1="21" y1="12" x2="23" y2="12"/>
              <line x1="4.22" y1="19.78" x2="5.64" y2="18.36"/>
              <line x1="18.36" y1="5.64" x2="19.78" y2="4.22"/>
            </svg>
            <span>Light</span>
          {:else}
            <!-- Moon icon -->
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
              <path d="M21 12.79A9 9 0 1 1 11.21 3 7 7 0 0 0 21 12.79z"/>
            </svg>
            <span>Dark</span>
          {/if}
        </button>
      </div>
    </div>

    <!-- Email view area — hidden in fullscreen reply mode -->
    <div
      class="email-view-area"
      style={replyStore.open && replyStore.fullscreen ? 'display:none' : ''}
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

    <!-- Vertical drag handle + Reply pane (split mode) -->
    {#if replyStore.open && !replyStore.fullscreen}
      <PaneResizer direction="vertical" onDrag={(d) => replyStore.resizeCompose(d)} />
      <div class="reply-pane-slot" style="height:{replyStore.composeHeight}px">
        <ReplyPane />
      </div>
    {:else if replyStore.open && replyStore.fullscreen}
      <div class="reply-pane-slot" style="flex:1 1 auto">
        <ReplyPane />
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

  /* Email view area: flex-fills the available space above the reply pane */
  .email-view-area {
    flex: 1 1 auto;
    min-height: 0;
    overflow: hidden;
    display: flex;
    flex-direction: column;
  }

  /* Reply pane slot: fixed height in split mode, flex in fullscreen */
  .reply-pane-slot {
    flex-shrink: 0;
    overflow: hidden;
    display: flex;
    flex-direction: column;
    min-height: 0;
  }
</style>
