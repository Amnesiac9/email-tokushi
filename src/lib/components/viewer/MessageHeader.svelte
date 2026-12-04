<script lang="ts">
  import type { MessageSummary } from '$lib/api';
  import { contextMenu } from '$lib/stores/contextMenu.svelte';
  import { searchStore } from '$lib/stores/search.svelte';
  import { draftStore } from '$lib/stores/draft.svelte';
  import { uiStore } from '$lib/stores/ui.svelte';

  let { message }: { message: MessageSummary } = $props();

  const senderLabel = $derived(message.from_name && message.from_name.toLowerCase() !== message.from_address.toLowerCase()
    ? message.from_name : message.from_address);

  /** Clicking the sender: their mail (search), write to them, copy the address. */
  function senderMenu(e: MouseEvent) {
    e.preventDefault();
    const address = message.from_address;
    if (!address) return;
    contextMenu.open(e, [
      { kind: 'header', label: address },
      { label: `Emails from ${senderLabel}`, icon: 'search', action: () => showMail(`from:${address}`) },
      { label: `Emails with ${senderLabel}`, icon: 'users', action: () => showMail(`participants:${address}`) },
      { kind: 'separator' },
      {
        label: 'New email',
        icon: 'draft',
        action: () => draftStore.openNew(message.account_id, {
          to: message.from_name && message.from_name !== address ? `${message.from_name} <${address}>` : address,
        }),
      },
      { label: 'Copy address', icon: 'copy', action: () => navigator.clipboard?.writeText(address) },
    ]);
  }

  function showMail(text: string) {
    if (uiStore.listCollapsed) uiStore.listCollapsed = false;
    searchStore.searchFor(text);
  }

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
      <button
        type="button"
        class="sender"
        title="Emails from this sender, and more"
        onclick={senderMenu}
        oncontextmenu={senderMenu}
      >
        {#if message.from_name && message.from_name.toLowerCase() !== message.from_address.toLowerCase()}
          <strong style="font-weight:var(--weight-medium)">{message.from_name}</strong>
          <span style="color:var(--text-tertiary)"> &lt;{message.from_address}&gt;</span>
        {:else}
          {message.from_address}
        {/if}
      </button>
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
  .sender {
    min-width: 0;
    margin: -1px -4px;
    padding: 1px 4px;
    border: none;
    border-radius: 4px;
    background: none;
    color: inherit;
    font: inherit;
    text-align: left;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    cursor: pointer;
  }

  .sender:hover {
    background: var(--bg-overlay);
    text-decoration: underline;
    text-decoration-color: var(--text-tertiary);
  }

  .message-recipients {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    color: var(--text-secondary);
  }
</style>
