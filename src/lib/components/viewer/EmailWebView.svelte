<script lang="ts">
  let { html, darkMode = false }: { html: string; darkMode?: boolean } = $props();

  // A new frame paints its blank (white) document before the email loads;
  // keep it hidden until `load` so the pane background shows instead.
  let loadedHtml = $state<string | null>(null);
  const ready = $derived(loadedHtml === html);

  let frame = $state<HTMLIFrameElement | null>(null);

  // WebKitGTK only scrolls a frame that has keyboard focus, so give it focus
  // when the pointer comes over it, unless the user is typing elsewhere.
  function focusFrame() {
    const active = document.activeElement as HTMLElement | null;
    const typing = active && active !== frame
      && (active.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(active.tagName));
    if (!typing) frame?.focus();
  }

  function onLoad() {
    loadedHtml = html;
    if (frame?.matches(':hover')) focusFrame();
  }

  // Shortcuts pressed while the email has focus arrive from its key bridge
  // (see MessageViewer); replay them where the app's handlers listen.
  const APP_KEYS = new Set(['Delete', 'Escape', 'z', 'Z', 'f', 'F']);
  $effect(() => {
    const onMessage = (e: MessageEvent) => {
      if (!frame || e.source !== frame.contentWindow) return;
      const k = (e.data as { tokushiKey?: { key?: unknown; ctrlKey?: unknown; metaKey?: unknown } } | null)?.tokushiKey;
      if (!k || typeof k.key !== 'string' || !APP_KEYS.has(k.key)) return;
      window.dispatchEvent(new KeyboardEvent('keydown', {
        key: k.key, ctrlKey: k.ctrlKey === true, metaKey: k.metaKey === true, cancelable: true,
      }));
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
