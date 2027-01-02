<script lang="ts">
  import { tick, untrack } from 'svelte';
  import { openEmailLink } from '$lib/links';
  import Icon from '$lib/components/ui/Icon.svelte';
  import { emailFind } from '$lib/stores/emailFind.svelte';

  let { html, darkMode = false, darkBg = '#1a1c1e', accountId, findable = false }: {
    html:       string;
    darkMode?:  boolean;
    /** The frame's background while dark (the colour theme's). */
    darkBg?:    string;
    /** Account the email is in (mailto: links write from it). */
    accountId?: string;
    /** The find bar (`emailFind`) searches this email (the reading pane's). */
    findable?:  boolean;
  } = $props();

  // A new frame paints its blank (white) document before the email loads;
  // keep it hidden until the email's HTML is parsed (its bridge script says
  // "ready"; `load` would also wait for every image).  A timer covers emails
  // where neither arrives promptly.
  let loadedHtml = $state<string | null>(null);
  const ready = $derived(loadedHtml === html);
  $effect(() => {
    const shown = html;
    const timer = setTimeout(() => (loadedHtml = shown), 1500);
    return () => clearTimeout(timer);
  });

  let frame = $state<HTMLIFrameElement | null>(null);

  /** The link under the pointer: its real address is shown (as browsers do). */
  let hoveredLink = $state<string | null>(null);

  /**
   * The email is wider than the frame: shrunk to fit, or at its original
   * size (scrolling sideways) after "Original size".  Each email starts fitted.
   */
  let wide = $state(false);
  let original = $state(false);
  $effect(() => {
    void html;
    hoveredLink = null;
    wide = false;
    original = false;
    found = null;
  });

  function toggleOriginal() {
    original = !original;
    frame?.contentWindow?.postMessage({ tokushiOriginal: original }, '*');
  }

  // ── Find in this email ────────────────────────────────────────────────────
  const finding = $derived(findable && emailFind.open);
  /** Matches in the shown email and which one is current (1-based; 0: none). */
  let found = $state<{ count: number; current: number } | null>(null);
  let findInput = $state<HTMLInputElement | null>(null);

  function postFind(message: { query: string } | { step: 1 | -1 }) {
    frame?.contentWindow?.postMessage({ tokushiFind: message }, '*');
  }

  /** Search the email for what's in the find box (nothing: the marks go). */
  function search() {
    found = null;
    postFind({ query: finding ? emailFind.query : '' });
  }

  // Opened (or closed): search, or clear the marks.
  $effect(() => {
    void finding;
    untrack(() => { if (loadedHtml !== null) search(); });
  });

  // The Find button or Ctrl+F: the cursor goes to the find box.  (Not when
  // this frame comes back with the bar already open: the list keeps the keys.)
  let focusSeen = emailFind.focusRequest;
  $effect(() => {
    const asked = emailFind.focusRequest;
    if (asked === focusSeen) return;
    focusSeen = asked;
    tick().then(() => { findInput?.focus(); findInput?.select(); });
  });

  function closeFind() {
    emailFind.close();
    frame?.focus();
  }

  function onFindKey(e: KeyboardEvent) {
    if (e.key === 'Enter') {
      e.preventDefault();
      postFind({ step: e.shiftKey ? -1 : 1 });
    } else if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      closeFind();
    }
  }

  // WebKitGTK only scrolls a frame that has keyboard focus, so give it focus
  // when the pointer is over it, unless the user is typing elsewhere.
  function focusFrame() {
    const active = document.activeElement as HTMLElement | null;
    if (active === frame) return;
    const typing = active
      && (active.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(active.tagName));
    if (!typing) frame?.focus();
  }

  function onLoad() {
    loadedHtml = html;
    if (frame?.matches(':hover')) focusFrame();
  }

  // Messages from the email's bridge script (see MessageViewer).
  const APP_KEYS = new Set(['Delete', 'Escape', 'z', 'Z', 'f', 'F', 'p', 'P', ',', '.']);
  $effect(() => {
    const onMessage = (e: MessageEvent) => {
      if (!frame || e.source !== frame.contentWindow) return;
      const data = e.data as {
        tokushiReady?: boolean;
        tokushiHover?: boolean;
        tokushiKey?: { key?: unknown; ctrlKey?: unknown; metaKey?: unknown };
        tokushiLink?: { href?: unknown; text?: unknown };
        tokushiLinkHover?: unknown;
        tokushiWide?: unknown;
        tokushiFound?: { count?: unknown; current?: unknown };
      } | null;
      if (data?.tokushiFound) {
        const { count, current } = data.tokushiFound;
        if (typeof count === 'number' && typeof current === 'number') found = { count, current };
      } else if (typeof data?.tokushiWide === 'boolean') {
        wide = data.tokushiWide;
      } else if (data && 'tokushiLinkHover' in data) {
        hoveredLink = typeof data.tokushiLinkHover === 'string' ? data.tokushiLinkHover : null;
      } else if (typeof data?.tokushiLink?.href === 'string') {
        openEmailLink(data.tokushiLink.href, accountId, typeof data.tokushiLink.text === 'string' ? data.tokushiLink.text : '');
      } else if (data?.tokushiReady) {
        loadedHtml = html;
        if (finding) search();
      } else if (data?.tokushiHover) {
        focusFrame();
      } else if (data?.tokushiKey) {
        // Replay shortcuts where the app's handlers listen.
        const k = data.tokushiKey;
        if (typeof k.key !== 'string' || !APP_KEYS.has(k.key)) return;
        if (k.key === 'Escape' && finding) {
          closeFind();
          return;
        }
        window.dispatchEvent(new KeyboardEvent('keydown', {
          key: k.key, ctrlKey: k.ctrlKey === true, metaKey: k.metaKey === true, cancelable: true,
        }));
      }
    };
    window.addEventListener('message', onMessage);
    return () => window.removeEventListener('message', onMessage);
  });
</script>

<div class="email-frame-container" class:finding role="presentation" onpointerenter={focusFrame} onpointerleave={() => (hoveredLink = null)}>
  {#if html}
    {#if finding}
      <div class="find-bar" role="search">
        <label class="find-field">
          <Icon name="search" size={13} />
          <input
            bind:this={findInput}
            value={emailFind.query}
            class="find-input"
            type="text"
            placeholder="Find in this email"
            aria-label="Find in this email"
            spellcheck="false"
            oninput={(e) => { emailFind.query = e.currentTarget.value; search(); }}
            onkeydown={onFindKey}
          />
        </label>
        {#if emailFind.query.trim() && found}
          <span class="find-count" class:none={found.count === 0} aria-live="polite">
            {found.count === 0 ? 'No results' : `${found.current} of ${found.count}${found.count >= 1000 ? '+' : ''}`}
          </span>
        {/if}
        <button type="button" class="find-btn" title="Previous (Shift+Enter)" aria-label="Previous match" disabled={!found?.count} onclick={() => postFind({ step: -1 })}>
          <Icon name="arrowUp" size={13} />
        </button>
        <button type="button" class="find-btn" title="Next (Enter)" aria-label="Next match" disabled={!found?.count} onclick={() => postFind({ step: 1 })}>
          <Icon name="arrowDown" size={13} />
        </button>
        <button type="button" class="find-btn" title="Close (Esc)" aria-label="Close find" onclick={closeFind}>
          <Icon name="close" size={13} />
        </button>
      </div>
    {/if}
    <iframe
      bind:this={frame}
      title="Email content"
      srcdoc={html}
      class="email-frame"
      style:background={darkMode ? darkBg : '#ffffff'}
      style:visibility={ready ? 'visible' : 'hidden'}
      sandbox="allow-scripts"
      onload={onLoad}
    ></iframe>
    {#if hoveredLink}
      <div class="link-status" role="status">{hoveredLink}</div>
    {/if}
    {#if wide && ready}
      <button
        type="button"
        class="fit-toggle"
        onclick={toggleOriginal}
        title={original ? 'Shrink the email to fit the window' : 'This email was shrunk to fit. Show it at its original size, scrolling sideways'}
      >
        {#if original}
          <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <polyline points="4 14 10 14 10 20"/><polyline points="20 10 14 10 14 4"/><line x1="14" y1="10" x2="21" y2="3"/><line x1="3" y1="21" x2="10" y2="14"/>
          </svg>
          Fit to window
        {:else}
          <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <polyline points="15 3 21 3 21 9"/><polyline points="9 21 3 21 3 15"/><line x1="21" y1="3" x2="14" y2="10"/><line x1="3" y1="21" x2="10" y2="14"/>
          </svg>
          Original size
        {/if}
      </button>
    {/if}
  {:else}
    <div class="empty-state">
      <svg width="28" height="28" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" style="opacity:0.25">
        <rect x="2" y="4" width="20" height="16" rx="2"/>
        <path d="m22 7-8.97 5.7a1.94 1.94 0 0 1-2.06 0L2 7"/>
      </svg>
    </div>
  {/if}
</div>

<style>
  /* Shrink-to-fit switch for wide emails, bottom-right (clear of the
     sideways scrollbar at the original size). */
  .fit-toggle {
    position: absolute;
    right: 18px;
    bottom: 18px;
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 4px 10px;
    border: 1px solid var(--border-muted);
    border-radius: 999px;
    background: var(--bg-overlay);
    box-shadow: var(--shadow-md);
    color: var(--text-secondary);
    font: inherit;
    font-size: var(--text-xs);
    cursor: pointer;
    z-index: 5;
  }
  .fit-toggle:hover { color: var(--text-primary); border-color: var(--border-strong); }

  /* Find in this email: a strip above it (so it never covers a match). */
  .email-frame-container.finding {
    display: flex;
    flex-direction: column;
  }

  .finding .email-frame {
    flex: 1;
    min-height: 0;
    height: auto;
  }

  .find-bar {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 2px;
    flex-shrink: 0;
    padding: 4px 10px;
    border-bottom: 1px solid var(--border-subtle);
    background: var(--bg-surface);
    color: var(--text-tertiary);
    font-size: var(--text-xs);
  }

  .find-field {
    display: flex;
    align-items: center;
    gap: 4px;
    width: 240px;
    padding: 0 8px;
    border: 1px solid var(--border-muted);
    border-radius: 5px;
    background: var(--bg-base, transparent);
  }

  .find-field:focus-within { border-color: var(--accent-border); }

  .find-input {
    flex: 1;
    min-width: 0;
    padding: 4px 2px;
    border: none;
    background: none;
    color: var(--text-primary);
    font: inherit;
    font-size: var(--text-sm);
    outline: none;
  }

  .find-input::placeholder { color: var(--text-tertiary); }

  .find-count {
    padding: 0 6px;
    white-space: nowrap;
    color: var(--text-secondary);
  }

  .find-count.none { color: var(--color-error); }

  .find-btn {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 24px;
    height: 24px;
    padding: 0;
    border: none;
    border-radius: 4px;
    background: none;
    color: var(--text-secondary);
    cursor: pointer;
  }

  .find-btn:hover:not(:disabled) { background: var(--accent-dim); color: var(--text-primary); }
  .find-btn:disabled { opacity: 0.35; cursor: default; }

  /* The address a hovered link really goes to, bottom-left (as in browsers). */
  .link-status {
    position: absolute;
    left: 6px;
    bottom: 6px;
    max-width: min(70%, 640px);
    padding: 3px 8px;
    border: 1px solid var(--border-muted);
    border-radius: 4px;
    background: var(--bg-overlay);
    box-shadow: var(--shadow-md);
    color: var(--text-secondary);
    font-size: var(--text-xs);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    pointer-events: none;
    z-index: 5;
  }
</style>
