<script lang="ts">
  import type { MessageSummary } from '$lib/api';
  import { messageStore } from '$lib/stores/messages.svelte';
  import { folderStore } from '$lib/stores/folders.svelte';
  import { settingsStore } from '$lib/stores/settings.svelte';
  import { clock } from '$lib/stores/clock.svelte';
  import { formatListDate, senderName } from '$lib/messageList';
  import { contextMenu } from '$lib/stores/contextMenu.svelte';
  import { messageMenu } from '$lib/menus';

  let {
    head,
    members,
    onopen,
  }: {
    /** The list row's message. */
    head:    MessageSummary;
    /** The conversation's messages in the list (shown until the rest load). */
    members: MessageSummary[];
    onopen:  (id: number) => void;
  } = $props();

  const messages = $derived(messageStore.threadOf(head) ?? members);

  /** Messages outside the list's folder get a folder tag. */
  function folderName(m: MessageSummary): string | null {
    if (messageStore.inView(m.account_id, m.folder_id)) return null;
    const f = folderStore.getFolders(m.account_id).find(f => f.id === m.folder_id);
    return f ? (f.name.split(f.delimiter ?? '/').pop() ?? f.name) : null;
  }
</script>

<div class="thread" role="group" aria-label="Messages in this conversation">
  {#each messages as m (m.id)}
    {@const where = folderName(m)}
    <div
      class="thread-msg"
      class:selected={messageStore.selectedId === m.id}
      class:unread={!m.is_read}
      class:compact={settingsStore.general.compactList}
      role="button"
      tabindex="0"
      onclick={() => onopen(m.id)}
      oncontextmenu={(e) => contextMenu.open(e, messageMenu(m, onopen, true))}
      onkeydown={(e) => e.key === 'Enter' && onopen(m.id)}
    >
      <span class="thread-dot"></span>
      <span class="thread-sender">
        {messageStore.isMine(m) ? 'You' : senderName(m)}
        {#if where}<span class="thread-folder">{where}</span>{/if}
      </span>
      <span class="thread-time" title={new Date(m.date).toLocaleString()}>
        {formatListDate(m.date, settingsStore.general.dateFormat, clock.today)}
      </span>
      <span class="thread-preview">{m.preview}</span>
    </div>
  {/each}
</div>

<style>
  .thread {
    position: relative;
    border-bottom: 1px solid var(--border-subtle);
    background: color-mix(in srgb, var(--bg-overlay) 45%, transparent);
  }

  /* Line down the gutter, under the row's expand strip. */
  .thread::before {
    content: '';
    position: absolute;
    top: 0;
    bottom: 10px;
    left: 10px;
    width: 1px;
    background: var(--border-muted);
  }

  .thread-msg {
    display: grid;
    grid-template-columns: 7px 1fr auto;
    grid-template-rows: auto auto;
    gap: 1px 8px;
    padding: 7px 32px 7px 26px;
    cursor: pointer;
    transition: background 80ms;
  }

  .thread-msg.compact {
    padding-top: 4px;
    padding-bottom: 4px;
  }

  .thread-msg + .thread-msg {
    border-top: 1px solid var(--border-subtle);
  }

  .thread-msg:hover    { background: var(--bg-overlay); }
  .thread-msg.selected { background: var(--accent-dim); }

  .thread-dot {
    grid-row: 1;
    grid-column: 1;
    width: 7px;
    height: 7px;
    margin-top: 5px;
    border-radius: 50%;
    background: var(--color-unread);
    opacity: 0;
  }

  .thread-msg.unread .thread-dot { opacity: 1; }

  .thread-sender {
    grid-row: 1;
    grid-column: 2;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--text-sm);
    color: var(--text-primary);
  }

  .thread-msg.unread .thread-sender { font-weight: var(--weight-semibold); }

  .thread-folder {
    display: inline-block;
    margin-left: 6px;
    padding: 0 5px;
    border-radius: 3px;
    background: var(--bg-overlay);
    color: var(--text-secondary);
    font-size: 10px;
    font-weight: var(--weight-normal);
    line-height: 15px;
    vertical-align: 1px;
  }

  .thread-time {
    grid-row: 1;
    grid-column: 3;
    font-size: var(--text-xs);
    color: var(--text-tertiary);
    white-space: nowrap;
  }

  .thread-preview {
    grid-row: 2;
    grid-column: 2 / 4;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--text-xs);
    color: var(--text-tertiary);
  }
</style>
