<script lang="ts">
  import MessageHeader from './MessageHeader.svelte';
  import EmailWebView from './EmailWebView.svelte';
  import { messageStore } from '$lib/stores/messages.svelte';

  const selectedHtml = $derived(() => {
    const body = messageStore.selectedBody;
    if (!body) return null;
    if (body.html) return body.html;
    if (body.text) {
      // Wrap plain text in minimal HTML
      const escaped = body.text
        .replace(/&/g, '&amp;')
        .replace(/</g, '&lt;')
        .replace(/>/g, '&gt;')
        .replace(/\n/g, '<br>');
      return `<html><body style="font-family:system-ui;padding:20px;line-height:1.6">${escaped}</body></html>`;
    }
    return null;
  });
</script>

<div style="display:flex;flex-direction:column;height:100%">
  {#if messageStore.selectedMessage}
    <MessageHeader message={messageStore.selectedMessage} />

    {#if messageStore.bodyLoading}
      <div class="empty-state">
        <div class="skeleton" style="width:200px;height:12px"></div>
      </div>
    {:else}
      <EmailWebView html={selectedHtml() ?? ''} />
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
