<script lang="ts">
  import type { MessageMeta } from '$lib/utils/tauri';

  let {
    message,
    selected  = false,
    hasDraft  = false,
    onclick,
  }: {
    message:   MessageMeta;
    selected?: boolean;
    hasDraft?: boolean;
    onclick?:  () => void;
  } = $props();

  function formatDate(iso: string): string {
    const d = new Date(iso);
    const now = new Date();
    if (d.toDateString() === now.toDateString()) {
      return d.toLocaleTimeString([], { hour: '2-digit', minute: '2-digit' });
    }
    const diffDays = (now.getTime() - d.getTime()) / 86400000;
    if (diffDays < 7) return d.toLocaleDateString([], { weekday: 'short' });
    return d.toLocaleDateString([], { month: 'short', day: 'numeric' });
  }
</script>

<div
  class="msg-item"
  class:selected
  class:unread={!message.is_read}
  role="button"
  tabindex="0"
  {onclick}
  onkeydown={(e) => e.key === 'Enter' && onclick?.()}
>
  <span class="msg-unread-dot"></span>
  <span class="msg-sender">{message.from_name || message.from_address}</span>
  <div class="msg-time-group">
    {#if hasDraft}
      <!-- Draft-in-progress indicator -->
      <span class="msg-draft-badge" title="Draft reply in progress">
        <svg width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round">
          <path d="M11 4H4a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-7"/>
          <path d="M18.5 2.5a2.121 2.121 0 0 1 3 3L12 15l-4 1 1-4 9.5-9.5z"/>
        </svg>
        Draft
      </span>
    {/if}
    <span class="msg-time">{formatDate(message.date)}</span>
  </div>
  <span class="msg-subject">{message.subject || '(no subject)'}</span>
  <span class="msg-preview">{message.preview}</span>
</div>

<style>
  .msg-time-group {
    grid-column: 3;
    grid-row: 1;
    display: flex;
    align-items: center;
    gap: 5px;
    white-space: nowrap;
  }

  .msg-draft-badge {
    display: inline-flex;
    align-items: center;
    gap: 3px;
    font-size: var(--text-xs);
    color: var(--accent);
    background: var(--accent-dim);
    border: 1px solid var(--accent-border);
    border-radius: 3px;
    padding: 1px 5px;
    line-height: 1.3;
    font-weight: var(--weight-medium);
  }
</style>
