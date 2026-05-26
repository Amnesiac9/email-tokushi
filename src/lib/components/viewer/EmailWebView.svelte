<script lang="ts">
  import darkreaderScript from '$lib/dark-reader/inject.js?raw';

  let { html }: { html: string } = $props();

  let iframeEl: HTMLIFrameElement | undefined = $state();

  function onLoad() {
    if (!iframeEl?.contentDocument) return;

    const doc = iframeEl.contentDocument;

    // Inject DarkReader before any paint
    const script = doc.createElement('script');
    script.textContent = darkreaderScript;
    (doc.head || doc.documentElement).appendChild(script);

    // Allow text selection inside email
    if (doc.body) {
      doc.body.style.setProperty('user-select', 'text');
      doc.body.style.setProperty('-webkit-user-select', 'text');
    }
  }
</script>

<div class="email-frame-container">
  {#if html}
    <iframe
      bind:this={iframeEl}
      title="Email content"
      srcdoc={html}
      class="email-frame"
      sandbox="allow-same-origin allow-popups allow-popups-to-escape-sandbox"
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
