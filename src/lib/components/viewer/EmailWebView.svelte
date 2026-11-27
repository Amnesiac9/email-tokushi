<script lang="ts">
  let { html, darkMode = false }: { html: string; darkMode?: boolean } = $props();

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
      } | null;
      if (data?.tokushiReady) {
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

<div class="email-frame-container" role="presentation" onpointerenter={focusFrame}>
  {#if html}
    <iframe
      bind:this={frame}
      title="Email content"
      srcdoc={html}
      class="email-frame"
      style:background={darkMode ? '#1a1c1e' : '#ffffff'}
      style:visibility={ready ? 'visible' : 'hidden'}
      sandbox="allow-scripts allow-popups allow-popups-to-escape-sandbox"
      onload={onLoad}
    ></iframe>
  {:else}
    <div class="empty-state">
      <svg width="28" height="28" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" style="opacity:0.25">
        <rect x="2" y="4" width="20" height="16" rx="2"/>
        <path d="m22 7-8.97 5.7a1.94 1.94 0 0 1-2.06 0L2 7"/>
      </svg>
    </div>
  {/if}
</div>
