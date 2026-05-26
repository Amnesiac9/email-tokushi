<script lang="ts">
  import type { MessageMeta } from '$lib/utils/tauri';

  let {
    message,
    selected = false,
    onclick,
  }: {
    message: MessageMeta;
    selected?: boolean;
    onclick?: () => void;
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
  <span class="msg-time">{formatDate(message.date)}</span>
  <span class="msg-subject">{message.subject || '(no subject)'}</span>
  <span class="msg-preview">{message.preview}</span>
</div>
