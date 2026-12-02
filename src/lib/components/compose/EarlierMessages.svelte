<script lang="ts">
  import QuotePreview from './QuotePreview.svelte';
  import { messageStore } from '$lib/stores/messages.svelte';
  import { settingsStore } from '$lib/stores/settings.svelte';
  import { clock } from '$lib/stores/clock.svelte';
  import { formatListDate, senderName } from '$lib/messageList';
  import { SvelteSet } from 'svelte/reactivity';

  /**
   * The conversation's messages before the one being replied to (your own
   * first email among them), for reference while writing: the reply quotes
   * only the message it answers, and not every sender quotes what came before.
   * Nothing here is added to the reply.
   */
  let { messageId }: { messageId: number } = $props();

  const original = $derived(messageStore.find(messageId));

  $effect(() => {
    const m = original;
    if (m?.conversation_id && !messageStore.threadOf(m)) messageStore.loadThread(m.account_id, m.conversation_id);
  });

  const earlier = $derived.by(() => {
    const m = original;
    const thread = m ? messageStore.threadOf(m) : undefined;
    if (!m || !thread) return [];
    const at = Date.parse(m.date);
    return thread.filter(o =>
      o.id !== m.id
      && !(m.internet_message_id && o.internet_message_id === m.internet_message_id)
      && Date.parse(o.date) < at);
  });

  const open = new SvelteSet<number>();
  function toggle(id: number) {
    if (open.has(id)) open.delete(id); else open.add(id);
  }
</script>

{#if earlier.length > 0}
  <section class="earlier" aria-label="Earlier in this conversation">
    <div class="earlier-title">
      Earlier in this conversation
      <span class="earlier-note">for reference, not added to your reply</span>
    </div>
    {#each earlier as m (m.id)}
      <button type="button" class="earlier-row" class:expanded={open.has(m.id)} aria-expanded={open.has(m.id)} onclick={() => toggle(m.id)}>
        <svg class="earlier-chevron" width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round">
          <path d="m9 6 6 6-6 6"/>
        </svg>
        <span class="earlier-sender">{messageStore.isMine(m) ? 'You' : senderName(m)}</span>
        <span class="earlier-time" title={new Date(m.date).toLocaleString()}>
          {formatListDate(m.date, settingsStore.general.dateFormat, clock.today)}
        </span>
        {#if !open.has(m.id)}<span class="earlier-preview">{m.preview}</span>{/if}
      </button>
      {#if open.has(m.id)}
        <QuotePreview messageId={m.id} reference />
      {/if}
    {/each}
  </section>
{/if}

<style>
  .earlier {
    margin-top: 16px;
    border-top: 1px solid var(--border-subtle);
  }

  .earlier-title {
    padding: 10px 14px 6px;
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
    color: var(--text-secondary);
  }

  .earlier-note {
    margin-left: 6px;
    font-weight: var(--weight-normal);
    color: var(--text-tertiary);
  }

  .earlier-row {
    display: grid;
    grid-template-columns: 10px auto 1fr auto;
    align-items: center;
    gap: 8px;
    width: 100%;
    padding: 6px 14px;
    border: none;
    border-top: 1px solid var(--border-subtle);
    background: none;
    color: var(--text-primary);
    font: inherit;
    font-size: var(--text-sm);
    text-align: left;
    cursor: pointer;
  }

  .earlier-row:hover { background: var(--bg-overlay); }

  .earlier-chevron {
    color: var(--text-tertiary);
    transition: transform 100ms;
  }

  .earlier-row.expanded .earlier-chevron { transform: rotate(90deg); }

  .earlier-sender {
    white-space: nowrap;
    font-weight: var(--weight-semibold);
  }

  .earlier-preview {
    grid-column: 3;
    grid-row: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-tertiary);
  }

  .earlier-time {
    grid-column: 4;
    grid-row: 1;
    white-space: nowrap;
    font-size: var(--text-xs);
    color: var(--text-tertiary);
  }
</style>
