<script lang="ts">
  import { api } from '$lib/api';
  import { emailDocument, HEIGHT_REPORTER } from '$lib/emailHtml';
  import { settingsStore } from '$lib/stores/settings.svelte';
  import { openEmailLink } from '$lib/links';
  import { messageStore } from '$lib/stores/messages.svelte';

  /**
   * The quoted original under a reply, exactly as it will be sent (the
   * backend adds it when sending; it isn't part of the editor's text).
   * With `reference`, an earlier message shown for reference only.
   */
  let { messageId, reference = false }: { messageId: number; reference?: boolean } = $props();

  let quote  = $state<string | null>(null);
  let images = $state<Record<string, string>>({});
  let failed = $state(false);

  $effect(() => {
    const id = messageId;
    quote = null;
    failed = false;
    Promise.all([api.getReplyQuote(id), api.getMessageImages(id).catch(() => ({}))])
      .then(([html, imgs]) => {
        if (id !== messageId) return;
        quote = html;
        images = imgs;
      })
      .catch(() => { if (id === messageId) failed = true; });
  });

  const dark = $derived(settingsStore.emailDark);
  // Remote images only if the original's are allowed (see the viewer).
  const remoteContent = $derived(messageStore.remoteAllowed(messageStore.find(messageId)));
  const doc = $derived(
    quote === null ? null : emailDocument({ html: quote }, images, { dark, remoteContent, extraScript: HEIGHT_REPORTER, palette: settingsStore.emailPalette })?.html
  );

  let frame  = $state<HTMLIFrameElement | null>(null);
  let height = $state(0);

  $effect(() => {
    const onMessage = (e: MessageEvent) => {
      if (!frame || e.source !== frame.contentWindow) return;
      const data = e.data as { tokushiHeight?: unknown; tokushiLink?: { href?: unknown; text?: unknown } } | null;
      const link = data?.tokushiLink;
      if (typeof link?.href === 'string') openEmailLink(link.href, undefined, typeof link.text === 'string' ? link.text : '');
      const h = data?.tokushiHeight;
      if (typeof h === 'number' && h > 0) height = Math.ceil(h);
    };
    window.addEventListener('message', onMessage);
    return () => window.removeEventListener('message', onMessage);
  });
</script>

{#if doc}
  <iframe
    bind:this={frame}
    class="quote-frame"
    title="Original message"
    srcdoc={doc}
    scrolling="no"
    tabindex="-1"
    style:height="{height || 120}px"
    style:background={dark ? settingsStore.emailPalette.bg : '#ffffff'}
    sandbox="allow-scripts"
  ></iframe>
{:else if failed}
  <p class="quote-note">{reference ? "This message couldn't be loaded." : "The original message couldn't be loaded; it will be quoted when sending if it's available."}</p>
{/if}

<style>
  .quote-frame {
    display: block;
    width: 100%;
    border: none;
    margin-top: 2px;
  }

  .quote-note {
    margin: 12px 14px;
    font-size: var(--text-xs);
    color: var(--text-tertiary);
  }
</style>
