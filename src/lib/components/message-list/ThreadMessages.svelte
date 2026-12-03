<script lang="ts">
  import type { MessageSummary } from '$lib/api';
  import { messageStore } from '$lib/stores/messages.svelte';
  import { folderStore } from '$lib/stores/folders.svelte';
  import { settingsStore } from '$lib/stores/settings.svelte';
  import { clock } from '$lib/stores/clock.svelte';
  import { formatListDate, senderName } from '$lib/messageList';
  import { contextMenu } from '$lib/stores/contextMenu.svelte';
  import { messageMenu } from '$lib/menus';
  import { isScheduled, outboxStore, outgoingKey, whenLabel, type Outgoing } from '$lib/stores/outbox.svelte';
  import { cancelSend, openDraft } from '$lib/draftActions';
  import { draftStore, type Draft } from '$lib/stores/draft.svelte';
  import { parseAddresses } from '$lib/addresses';
  import Icon from '$lib/components/ui/Icon.svelte';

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
  /** Your drafts in this conversation: written here, then ones saved elsewhere. */
  // A reply just opened shows once something's written in it.
  const drafts = $derived(draftStore.draftsIn(messages).filter(d => d.savedAt !== null || d.isDirty));
  const draftsElsewhere = $derived(messageStore.draftsOf(head));

  /** Who a draft goes to, by name where there is one. */
  function draftTo(d: Draft): string {
    const names = parseAddresses([d.toAddress, d.ccAddress].filter(Boolean).join(', ')).map(a => a.name || a.address);
    return names.length ? `To ${names.join(', ')}` : 'No recipients yet';
  }

  function draftPreview(text: string): string {
    const t = text.replace(/\s+/g, ' ').trim();
    return t ? t.slice(0, 200) : '(nothing written yet)';
  }

  /** Your replies on their way (newest first, like the thread). */
  const outgoing = $derived(outboxStore.standIns(messages, m => messageStore.isMine(m)).reverse());

  function status(o: Outgoing): string {
    switch (o.item.status) {
      case 'queued': {
        if (isScheduled(o)) return 'Scheduled';
        const left = outboxStore.secondsLeft(o);
        return left > 0 ? `Sending in ${left} s` : 'Sending…';
      }
      case 'sending': return 'Sending…';
      case 'sent':    return 'Sent';
      default:        return "Couldn't send";
    }
  }

  /** Messages outside the list's folder get a folder tag. */
  function folderName(m: MessageSummary): string | null {
    if (messageStore.inView(m.account_id, m.folder_id)) return null;
    const f = folderStore.getFolders(m.account_id).find(f => f.id === m.folder_id);
    return f ? (f.name.split(f.delimiter ?? '/').pop() ?? f.name) : null;
  }
</script>

<div class="thread" role="group" aria-label="Messages in this conversation">
  {#each drafts as d (d.id)}
    <div
      class="thread-msg draft"
      class:selected={draftStore.activeDraftId === d.id}
      class:compact={settingsStore.general.compactList}
      role="button"
      tabindex="0"
      title="Open this draft"
      onclick={() => openDraft(d)}
      onkeydown={(e) => e.key === 'Enter' && openDraft(d)}
    >
      <span class="thread-dot"></span>
      <span class="thread-sender"><span class="thread-draft">Draft</span>{draftTo(d)}</span>
      <span class="thread-end">
        {#if d.savedAt}
          <span class="thread-time" title="Saved {new Date(d.savedAt).toLocaleString()}">
            {formatListDate(new Date(d.savedAt).toISOString(), settingsStore.general.dateFormat, clock.today)}
          </span>
        {/if}
        <button
          type="button"
          class="thread-delete"
          title="Delete draft"
          aria-label="Delete draft"
          onclick={(e) => { e.stopPropagation(); draftStore.discardWithUndo(d.id); }}
          onkeydown={(e) => e.stopPropagation()}
        ><Icon name="trash" size={12} /></button>
      </span>
      <span class="thread-preview">{draftPreview(d.bodyText)}</span>
    </div>
  {/each}
  {#each draftsElsewhere as m (m.id)}
    <div
      class="thread-msg draft"
      class:compact={settingsStore.general.compactList}
      role="button"
      tabindex="0"
      title="Saved on another device or in another app: open it to keep writing"
      onclick={() => draftStore.editServerDraft(m)}
      onkeydown={(e) => e.key === 'Enter' && draftStore.editServerDraft(m)}
    >
      <span class="thread-dot"></span>
      <span class="thread-sender"><span class="thread-draft">Draft</span>{m.to_addresses ? `To ${parseAddresses(m.to_addresses).map(a => a.name || a.address).join(', ')}` : 'No recipients yet'}</span>
      <span class="thread-end">
        <span class="thread-time" title="Saved {new Date(m.date).toLocaleString()}">
          {formatListDate(m.date, settingsStore.general.dateFormat, clock.today)}
        </span>
        <button
          type="button"
          class="thread-delete"
          title="Delete draft"
          aria-label="Delete draft"
          onclick={(e) => { e.stopPropagation(); messageStore.removeThreadDraft(m); }}
          onkeydown={(e) => e.stopPropagation()}
        ><Icon name="trash" size={12} /></button>
      </span>
      <span class="thread-preview">{draftPreview(m.preview)}</span>
    </div>
  {/each}
  {#each outgoing as o (outgoingKey(o))}
    <div class="thread-msg outgoing" title={o.item.status === 'failed' ? (o.item.error?.message ?? '') : undefined}>
      <span class="thread-dot"></span>
      <span class="thread-sender">
        You
        <span class="thread-folder thread-status {o.item.status}">{status(o)}</span>
        {#if isScheduled(o)}
          <button type="button" class="thread-cancel" disabled={o.cancelling} title="Don't send it yet: back to a draft" onclick={() => cancelSend(o)}>Edit</button>
        {:else if o.item.status === 'queued' && outboxStore.secondsLeft(o) > 0}
          <button type="button" class="thread-cancel" disabled={o.cancelling} onclick={() => cancelSend(o)}>Cancel</button>
        {/if}
      </span>
      <span class="thread-time" title={new Date(o.item.send_at).toLocaleString()}>
        {isScheduled(o) ? whenLabel(o.item.send_at, clock.today) : formatListDate(o.item.send_at, settingsStore.general.dateFormat, clock.today)}
      </span>
      <span class="thread-preview">{o.item.preview}</span>
    </div>
  {/each}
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

  .thread-msg.outgoing { cursor: default; }
  .thread-msg.outgoing:hover { background: none; }

  .thread-status {
    background: var(--accent-dim);
    color: var(--accent);
    font-variant-numeric: tabular-nums;
  }

  .thread-status.sent {
    background: color-mix(in srgb, var(--color-success) 16%, transparent);
    color: var(--color-success);
  }

  .thread-status.failed {
    background: color-mix(in srgb, var(--color-error) 14%, transparent);
    color: var(--color-error);
  }

  .thread-cancel {
    margin-left: 4px;
    padding: 0 4px;
    border: none;
    border-radius: 3px;
    background: none;
    color: var(--text-secondary);
    font: inherit;
    font-size: 11px;
    font-weight: var(--weight-normal);
    text-decoration: underline;
    cursor: pointer;
  }

  .thread-cancel:hover { color: var(--text-primary); }

  .thread-time {
    grid-row: 1;
    grid-column: 3;
    font-size: var(--text-xs);
    color: var(--text-tertiary);
    white-space: nowrap;
  }

  /* Drafts: a red "Draft" (as Outlook marks them) and a delete button on hover. */
  .thread-draft {
    margin-right: 6px;
    color: var(--color-error);
    font-weight: var(--weight-semibold);
  }

  .thread-end {
    grid-row: 1;
    grid-column: 3;
    display: flex;
    align-items: center;
    gap: 4px;
  }

  .thread-delete {
    display: flex;
    padding: 2px;
    margin: -2px -4px -2px 0;
    border: none;
    border-radius: 3px;
    background: none;
    color: var(--text-tertiary);
    cursor: pointer;
    opacity: 0;
    transition: opacity 80ms;
  }

  .thread-msg:hover .thread-delete,
  .thread-msg:focus-within .thread-delete { opacity: 1; }

  .thread-delete:hover {
    color: var(--color-error);
    background: color-mix(in srgb, var(--color-error) 12%, transparent);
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
