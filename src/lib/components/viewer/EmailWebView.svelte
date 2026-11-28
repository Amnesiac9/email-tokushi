<script lang="ts">
  import { openEmailLink } from '$lib/links';

  let { html, darkMode = false, darkBg = '#1a1c1e', accountId }: {
    html:       string;
    darkMode?:  boolean;
    /** The frame's background while dark (the colour theme's). */
    darkBg?:    string;
    /** Account the email is in (mailto: links write from it). */
    accountId?: string;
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
  $effect(() => {
    void html;
    hoveredLink = null;
  });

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
  const APP_KEYS = new Set(['Delete', 'Escape', 'z', 'Z', 'f', 'F']);
  $effect(() => {
    const onMessage = (e: MessageEvent) => {
      if (!frame || e.source !== frame.contentWindow) return;
      const data = e.data as {
        tokushiReady?: boolean;
        tokushiHover?: boolean;
        tokushiKey?: { key?: unknown; ctrlKey?: unknown; metaKey?: unknown };
        tokushiLink?: { href?: unknown; text?: unknown };
        tokushiLinkHover?: unknown;
      } | null;
      if (data && 'tokushiLinkHover' in data) {
        hoveredLink = typeof data.tokushiLinkHover === 'string' ? data.tokushiLinkHover : null;
      } else if (typeof data?.tokushiLink?.href === 'string') {
        openEmailLink(data.tokushiLink.href, accountId, typeof data.tokushiLink.text === 'string' ? data.tokushiLink.text : '');
      } else if (data?.tokushiReady) {
        loadedHtml = html;
      } else if (data?.tokushiHover) {
        focusFrame();
      } else if (data?.tokushiKey) {
        // Replay shortcuts where the app's handlers listen.
        const k = data.tokushiKey;
        if (typeof k.key !== 'string' || !APP_KEYS.has(k.key)) return;
        window.dispatchEvent(new KeyboardEvent('keydown', {
          key: k.key, ctrlKey: k.ctrlKey === true, metaKey: k.metaKey === true, cancelable: true,
        }));
      }
    };
    window.addEventListener('message', onMessage);
    return () => window.removeEventListener('message', onMessage);
  });
</script>

<div class="email-frame-container" role="presentation" onpointerenter={focusFrame} onpointerleave={() => (hoveredLink = null)}>
  {#if html}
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
