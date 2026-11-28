<script lang="ts">
  import { uiStore, type SettingsNav } from '$lib/stores/ui.svelte';
  import { accountStore } from '$lib/stores/accounts.svelte';

  const nav = $derived(uiStore.settingsNav);

  function isActive(item: SettingsNav): boolean {
    if (item.type === 'general' && nav.type === 'general') {
      return item.category === nav.category;
    }
    if (item.type === 'account' && nav.type === 'account') {
      return item.accountId === nav.accountId;
    }
    return false;
  }

  function go(item: SettingsNav) {
    uiStore.navigateSettings(item);
  }

  type GeneralCategory = 'reading' | 'composing' | 'notifications' | 'appearance' | 'window' | 'accounts' | 'updates';

  const generalItems: { label: string; category: GeneralCategory }[] = [
    { label: 'Reading',       category: 'reading' },
    { label: 'Composing',     category: 'composing' },
    { label: 'Notifications', category: 'notifications' },
    { label: 'Appearance',    category: 'appearance' },
    { label: 'Window & tray', category: 'window' },
    { label: 'Accounts',      category: 'accounts' },
    { label: 'Updates',       category: 'updates' },
  ];
</script>

<nav class="settings-nav">
  <div class="nav-section">
    <span class="nav-section-label">General</span>
    {#each generalItems as item}
      <button
        class="nav-item"
        class:active={isActive({ type: 'general', category: item.category })}
        onclick={() => go({ type: 'general', category: item.category })}
      >
        {item.label}
      </button>
    {/each}
  </div>

  {#if accountStore.accounts.length > 0}
    <div class="nav-section">
      <span class="nav-section-label">Accounts</span>
      {#each accountStore.accounts as account}
        <button
          class="nav-item account-nav-item"
          class:active={isActive({ type: 'account', accountId: account.id })}
          onclick={() => go({ type: 'account', accountId: account.id })}
          title={account.email}
        >
          <span class="acct-avatar">{account.email[0].toUpperCase()}</span>
          <span class="acct-label">{account.email}</span>
        </button>
      {/each}
    </div>
  {/if}
</nav>

<style>
  .settings-nav {
    width: 200px;
    min-width: 200px;
    flex-shrink: 0;
    border-right: 1px solid var(--border-subtle);
    padding: 16px 8px;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 20px;
  }

  .nav-section {
    display: flex;
    flex-direction: column;
    gap: 1px;
  }

  .nav-section-label {
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
    color: var(--text-tertiary);
    letter-spacing: var(--tracking-wider);
    text-transform: uppercase;
    padding: 0 8px 6px;
  }

  .nav-item {
    display: flex;
    align-items: center;
    gap: 8px;
    width: 100%;
    padding: 6px 10px;
    border: none;
    border-radius: 5px;
    background: transparent;
    color: var(--text-secondary);
    font-size: var(--text-sm);
    font-family: var(--font-sans);
    text-align: left;
    cursor: pointer;
    transition: background 80ms, color 80ms;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .nav-item:hover {
    background: var(--bg-overlay);
    color: var(--text-primary);
  }

  .nav-item.active {
    background: var(--accent-dim);
    color: var(--accent);
    font-weight: var(--weight-medium);
  }

  .account-nav-item {
    padding: 5px 8px;
  }

  .acct-avatar {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 20px;
    height: 20px;
    border-radius: 50%;
    background: var(--accent-dim);
    border: 1px solid var(--accent-border);
    color: var(--accent);
    font-size: 10px;
    font-weight: var(--weight-semibold);
    flex-shrink: 0;
  }

  .acct-label {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }
</style>
