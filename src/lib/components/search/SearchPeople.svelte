<script lang="ts">
  // The People tab: who you've mailed with that the search names.
  import Avatar from '$lib/components/ui/Avatar.svelte';
  import Icon from '$lib/components/ui/Icon.svelte';
  import Marked from '$lib/components/ui/Marked.svelte';
  import { initials, softColor } from '$lib/avatars';
  import { messageStore } from '$lib/stores/messages.svelte';
  import { searchStore } from '$lib/stores/search.svelte';
  import { draftStore } from '$lib/stores/draft.svelte';
  import { settingsStore } from '$lib/stores/settings.svelte';
  import { accountStore } from '$lib/stores/accounts.svelte';
  import type { PersonResult } from '$lib/api';

  let { onsearch }: { onsearch: (text: string) => void } = $props();

  function emailsFrom(p: PersonResult) {
    messageStore.setSearchTab('mail');
    onsearch(`from:${p.address}`);
  }

  function emailsWith(p: PersonResult) {
    messageStore.setSearchTab('mail');
    onsearch(`participants:${p.address}`);
  }

  function write(p: PersonResult) {
    const from = messageStore.searchScope.kind === 'all'
      ? (settingsStore.defaultAccountId ?? accountStore.mailAccounts[0]?.id)
      : messageStore.searchScope.accountId;
    if (from) draftStore.openNew(from, { to: p.name ? `${p.name} <${p.address}>` : p.address });
  }
</script>

{#if searchStore.loading && !searchStore.people.length}
  <div class="empty">Looking for people…</div>
{:else if !searchStore.people.length}
  <div class="empty">No one you've mailed with matches “{messageStore.searchText.trim()}”</div>
{:else}
  {#each searchStore.people as p (p.address)}
    <div class="person">
      <button type="button" class="person-main" title="Emails from {p.name || p.address}" onclick={() => emailsFrom(p)}>
        <Avatar text={initials(p.name, p.address)} color={softColor(p.address)} size={32} />
        <span class="person-text">
          <span class="person-name"><Marked text={p.name || p.address} words={messageStore.highlight} /></span>
          {#if p.name}<span class="person-address"><Marked text={p.address} words={messageStore.highlight} /></span>{/if}
          <span class="person-count">{p.count} {p.count === 1 ? 'email' : 'emails'}</span>
        </span>
      </button>
      <div class="person-actions">
        <button type="button" class="act" title="Emails from or to {p.name || p.address}" onclick={() => emailsWith(p)}>
          <Icon name="users" size={13} />
        </button>
        <button type="button" class="act" title="New email to {p.name || p.address}" onclick={() => write(p)}>
          <Icon name="draft" size={13} />
        </button>
      </div>
    </div>
  {/each}
{/if}

<style>
  .empty {
    padding: 48px 16px;
    text-align: center;
    font-size: var(--text-sm);
    color: var(--text-tertiary);
  }

  .person {
    display: flex;
    align-items: center;
    border-bottom: 1px solid var(--border-subtle);
  }

  .person:hover { background: var(--bg-overlay); }

  .person-main {
    display: flex;
    align-items: center;
    gap: 10px;
    flex: 1;
    min-width: 0;
    padding: 9px 4px 9px 12px;
    border: none;
    background: none;
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: pointer;
  }

  .person-text {
    display: flex;
    flex-direction: column;
    min-width: 0;
  }

  .person-name,
  .person-address {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .person-name {
    font-size: var(--text-sm);
    font-weight: var(--weight-medium);
    color: var(--text-primary);
  }

  .person-address,
  .person-count {
    font-size: var(--text-xs);
    color: var(--text-tertiary);
  }

  .person-actions {
    display: flex;
    gap: 2px;
    padding-right: 8px;
    opacity: 0;
  }

  .person:hover .person-actions,
  .person:focus-within .person-actions { opacity: 1; }

  .act {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 26px;
    height: 26px;
    border: none;
    border-radius: 5px;
    background: none;
    color: var(--text-secondary);
    cursor: pointer;
  }

  .act:hover {
    background: var(--accent-dim);
    color: var(--accent);
  }
</style>
