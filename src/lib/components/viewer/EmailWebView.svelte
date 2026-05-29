<script lang="ts">
  let { html, darkMode = false }: { html: string; darkMode?: boolean } = $props();
</script>

<div class="email-frame-container">
  {#if html}
    <iframe
      title="Email content"
      srcdoc={html}
      class="email-frame"
      style="background: {darkMode ? '#1a1c1e' : '#ffffff'}"
      sandbox="allow-scripts allow-popups allow-popups-to-escape-sandbox"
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
