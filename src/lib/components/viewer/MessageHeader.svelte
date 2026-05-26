<script lang="ts">
  import type { MessageMeta } from '$lib/utils/tauri';

  let { message }: { message: MessageMeta } = $props();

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
        {#if message.from_name}
          <strong style="font-weight:var(--weight-medium)">{message.from_name}</strong>
          <span style="color:var(--text-tertiary)"> &lt;{message.from_address}&gt;</span>
        {:else}
          {message.from_address}
        {/if}
      </span>
    </div>
    <div class="message-meta-row">
      <span class="message-meta-label">Date</span>
      <span>{formatFullDate(message.date)}</span>
    </div>
  </div>
</div>
