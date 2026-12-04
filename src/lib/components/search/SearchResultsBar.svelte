<script lang="ts">
  // Under the search box: results tabs (Mail, Attachments, People, Events)
  // and where to search (every account, one, or the folder that was open).
  import Icon from '$lib/components/ui/Icon.svelte';
  import { accountStore } from '$lib/stores/accounts.svelte';
  import { folderStore } from '$lib/stores/folders.svelte';
  import { messageStore, type SearchScope, type SearchTab } from '$lib/stores/messages.svelte';
  import { searchStore } from '$lib/stores/search.svelte';
  import type { IconName } from '$lib/components/ui/icons';

  const TABS: { tab: SearchTab; label: string; icon: IconName }[] = [
    { tab: 'mail',        label: 'Mail',        icon: 'mail' },
    { tab: 'attachments', label: 'Attachments', icon: 'paperclip' },
    { tab: 'people',      label: 'People',      icon: 'users' },
    { tab: 'events',      label: 'Events',      icon: 'calendar' },
  ];

  const folder = $derived(messageStore.searchableFolder);
  const folderName = $derived.by(() => {
    if (!folder) return '';
    const f = folderStore.getFolders(folder.account_id).find(x => x.id === folder.folder_id);
    return f ? f.name.split(f.delimiter ?? '/').pop() ?? f.name : '';
  });

  const scopeValue = $derived(scopeKey(messageStore.searchScope));

  function scopeKey(s: SearchScope): string {
    return s.kind === 'all' ? 'all' : s.kind === 'account' ? `a:${s.accountId}` : `f:${s.accountId}/${s.folderId}`;
  }

  function onScope(e: Event) {
    const v = (e.target as HTMLSelectElement).value;
    let scope: SearchScope = { kind: 'all' };
    if (v.startsWith('a:')) scope = { kind: 'account', accountId: v.slice(2) };
    else if (v.startsWith('f:') && folder) scope = { kind: 'folder', accountId: folder.account_id, folderId: folder.folder_id };
    searchStore.reset();
    messageStore.setSearchScope(scope);
    searchStore.loadTab();
  }

  function pickTab(tab: SearchTab) {
    messageStore.setSearchTab(tab);
    searchStore.loadTab();
  }
</script>

<div class="results-wrap">
<div class="results-bar">
  <div class="tabs" role="tablist" aria-label="Search results">
    {#each TABS as t (t.tab)}
      <button
        type="button"
        class="tab"
        class:current={messageStore.searchTab === t.tab}
        role="tab"
        aria-selected={messageStore.searchTab === t.tab}
        title={t.label}
        onclick={() => pickTab(t.tab)}
      >
        <Icon name={t.icon} size={12} />
        <span class="tab-label">{t.label}</span>
      </button>
    {/each}
  </div>
  <label class="scope" title="Where to search">
    <span class="scope-label">In</span>
    <select class="scope-select" value={scopeValue} onchange={onScope} aria-label="Where to search">
      <option value="all">All accounts</option>
      {#each accountStore.mailAccounts as a (a.id)}
        <option value="a:{a.id}">{accountStore.name(a)}</option>
      {/each}
      {#if folder && folderName}
        <option value="f:{folder.account_id}/{folder.folder_id}">{folderName} ({accountStore.label(folder.account_id)})</option>
      {/if}
    </select>
  </label>
</div>
</div>

{#each messageStore.searchWarnings as w (w)}
  <div class="warning" role="status"><Icon name="alert" size={12} /> {w}</div>
{/each}

<style>
  .results-wrap {
    container-type: inline-size;
    flex-shrink: 0;
  }

  .results-bar {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 4px 8px 0;
    border-bottom: 1px solid var(--border-subtle);
    flex-shrink: 0;
    min-width: 0;
  }

  .tabs {
    display: flex;
    gap: 2px;
    flex-shrink: 0;
  }

  .tab {
    display: flex;
    align-items: center;
    gap: 5px;
    padding: 5px 7px 6px;
    border: none;
    border-bottom: 2px solid transparent;
    background: none;
    color: var(--text-tertiary);
    font: inherit;
    font-size: var(--text-xs);
    font-weight: var(--weight-medium);
    white-space: nowrap;
    cursor: pointer;
  }

  .tab:hover { color: var(--text-primary); }

  .tab.current {
    color: var(--accent);
    border-bottom-color: var(--accent);
  }

  /* Narrow lists: icons only for the tabs not shown. */
  @container (max-width: 380px) {
    .tab:not(.current) .tab-label,
    .scope-label { display: none; }
    .scope-select { max-width: 96px; }
  }

  .scope {
    display: flex;
    align-items: center;
    gap: 4px;
    margin-left: auto;
    padding-bottom: 3px;
    min-width: 0;
    font-size: var(--text-xs);
    color: var(--text-tertiary);
  }

  .scope-select {
    min-width: 0;
    max-width: 130px;
    padding: 2px 4px;
    border: 1px solid var(--border-subtle);
    border-radius: 4px;
    background: var(--bg-elevated);
    color: var(--text-secondary);
    font: inherit;
    text-overflow: ellipsis;
    cursor: pointer;
  }

  .warning {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 5px 12px;
    border-bottom: 1px solid var(--border-subtle);
    font-size: var(--text-xs);
    color: var(--color-warning);
    flex-shrink: 0;
  }
</style>
