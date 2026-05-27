<script lang="ts">
  import MessageHeader from './MessageHeader.svelte';
  import EmailWebView from './EmailWebView.svelte';
  import { messageStore } from '$lib/stores/messages.svelte';

  // ── Dark / light mode toggle ─────────────────────────────────────────────────
  let darkMode = $state(false);

  // ── Head injection helpers ───────────────────────────────────────────────────

  const LAYOUT_RESET = `
  html, body { max-width: 100% !important; overflow-x: hidden !important; }
  body { user-select: text !important; -webkit-user-select: text !important; }
  img  { max-width: 100% !important; height: auto !important; display: inline-block; }
  a    { word-break: break-all; }
  pre, code { white-space: pre-wrap; word-break: break-word; }
  table { max-width: 100% !important; }`;

  function headInject(dark: boolean): string {
    if (dark) {
      // CSS-invert trick: inverts the whole document to dark, then double-inverts
      // images/video so they render with their original colours.
      return `
<meta name="color-scheme" content="dark">
<style id="__tokushi_reset">${LAYOUT_RESET}
</style>
<style id="__tokushi_dark">
  html { filter: invert(1) hue-rotate(180deg) !important; }
  img, video { filter: invert(1) hue-rotate(180deg) !important; }
</style>`;
    } else {
      // Light / "as sent": prevent WebKit from applying its automatic dark-mode
      // remapping (which turns backgrounds dark but leaves hardcoded black text).
      return `
<meta name="color-scheme" content="light only">
<style id="__tokushi_reset">
  :root { color-scheme: light !important; }${LAYOUT_RESET}
</style>`;
    }
  }

  function preprocessHtml(raw: string, dark: boolean): string {
    const inject = headInject(dark);
    if (/<head(\s[^>]*)?>/.test(raw)) {
      return raw.replace(/<head(\s[^>]*)?>/i, (m) => m + inject);
    }
    if (/<html(\s[^>]*)?>/.test(raw)) {
      return raw.replace(/<html(\s[^>]*)?>/i, (m) => m + `<head>${inject}</head>`);
    }
    return `<html><head>${inject}</head><body>${raw}</body></html>`;
  }

  // ── Derived HTML ─────────────────────────────────────────────────────────────

  const selectedHtml = $derived.by(() => {
    const body = messageStore.selectedBody;
    if (!body) return null;

    // darkMode is read here so the derivation re-runs when the toggle changes.
    const dark = darkMode;

    if (body.html != null && body.html.length > 0) {
      return preprocessHtml(body.html, dark);
    }

    if (body.text != null) {
      const trimmed = body.text.trim();
      if (trimmed.length === 0) {
        return preprocessHtml(
          `<html><body style="font-family:system-ui;padding:20px;color:#888;font-size:14px">(No content)</body></html>`,
          dark
        );
      }
      const escaped = trimmed
        .replace(/&/g, '&amp;')
        .replace(/</g, '&lt;')
        .replace(/>/g, '&gt;')
        .replace(/\n/g, '<br>');
      return preprocessHtml(
        `<html><body style="font-family:system-ui;padding:20px;line-height:1.6;color:#1a1a1a">${escaped}</body></html>`,
        dark
      );
    }

    return null;
  });
</script>

<div style="display:flex;flex-direction:column;height:100%">
  {#if messageStore.selectedMessage}
    <MessageHeader message={messageStore.selectedMessage} />

    <!-- Viewer toolbar: dark/light toggle -->
    <div class="viewer-toolbar">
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
      <EmailWebView html={selectedHtml ?? ''} />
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
    justify-content: flex-end;
    align-items: center;
    padding: 3px 8px;
    border-bottom: 1px solid var(--border-subtle);
    gap: 4px;
    min-height: 28px;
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
    background: var(--bg-hover);
    color: var(--text-primary);
  }
</style>
