<script lang="ts">
  import type { MessageSummary } from '$lib/api';

  let { message }: { message: MessageSummary } = $props();

  function formatFullDate(iso: string): string {
    return new Date(iso).toLocaleString([], {
      weekday: 'short', month: 'short', day: 'numeric',
      year: 'numeric', hour: '2-digit', minute: '2-digit',
    });
  }
</script>

<div class="message-header">
  <div class="message-subject-line">{message.subject || '(no subject)'}</div>
  <div class="message-meta">
    <div class="message-meta-row">
      <span class="message-meta-label">From</span>
      <span>
        {#if message.from_name && message.from_name.toLowerCase() !== message.from_address.toLowerCase()}
          <strong style="font-weight:var(--weight-medium)">{message.from_name}</strong>
          <span style="color:var(--text-tertiary)"> &lt;{message.from_address}&gt;</span>
        {:else}
          {message.from_address}
        {/if}
      </span>
    </div>
    {#if message.to_addresses}
      <div class="message-meta-row">
        <span class="message-meta-label">To</span>
        <span class="message-recipients">{message.to_addresses}</span>
      </div>
    {/if}
    {#if message.cc_addresses}
      <div class="message-meta-row">
        <span class="message-meta-label">Cc</span>
        <span class="message-recipients">{message.cc_addresses}</span>
      </div>
    {/if}
    <div class="message-meta-row">
      <span class="message-meta-label">Date</span>
      <span>{formatFullDate(message.date)}</span>
    </div>
  </div>
</div>

<style>
  .message-recipients {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-secondary);
  }
</style>
