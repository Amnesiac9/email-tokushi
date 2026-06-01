<script lang="ts">
  import { settingsStore } from '$lib/stores/settings.svelte';
  import { accountStore } from '$lib/stores/accounts.svelte';
  import { uiStore } from '$lib/stores/ui.svelte';
</script>

<div class="panel">
  <h2 class="panel-title">Accounts</h2>

  <section class="setting-group">
    <h3 class="group-title">Default account</h3>
    <div class="setting-row">
      <div class="setting-info">
        <span class="setting-label">Send new emails from</span>
        <span class="setting-desc">Used when composing a new message without a specific account selected.</span>
      </div>
      <div class="setting-control">
        <select
          class="select-input"
          value={settingsStore.defaultAccountId ?? ''}
          onchange={(e) => settingsStore.setDefaultAccount((e.target as HTMLSelectElement).value)}
        >
          {#each accountStore.accounts as account}
            <option value={account.id}>{account.email}</option>
          {/each}
        </select>
      </div>
    </div>
  </section>

  {#if accountStore.accounts.length > 0}
    <section class="setting-group">
      <h3 class="group-title">Account settings</h3>
      {#each accountStore.accounts as account}
        <div class="setting-row account-link-row">
          <div class="setting-info">
            <span class="acct-avatar">{account.email[0].toUpperCase()}</span>
            <span class="setting-label">{account.email}</span>
          </div>
          <button
            class="goto-btn"
            onclick={() => uiStore.navigateSettings({ type: 'account', accountId: account.id })}
          >
            Settings
            <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5">
              <path d="M9 18l6-6-6-6"/>
            </svg>
          </button>
        </div>
      {/each}
    </section>
  {/if}
</div>

<style>
  @import '../settings-shared.css';

  .account-link-row {
    gap: 12px;
  }

  .account-link-row .setting-info {
    flex-direction: row;
    align-items: center;
    gap: 10px;
  }

  .acct-avatar {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 24px;
    height: 24px;
    border-radius: 50%;
    background: var(--accent-dim);
    border: 1px solid var(--accent-border);
    color: var(--accent);
    font-size: 11px;
    font-weight: var(--weight-semibold);
    flex-shrink: 0;
  }

  .goto-btn {
    display: flex;
    align-items: center;
    gap: 4px;
    background: transparent;
    border: 1px solid var(--border-muted);
    border-radius: 5px;
    color: var(--text-secondary);
    font-size: var(--text-xs);
    font-family: var(--font-sans);
    padding: 4px 10px;
    cursor: pointer;
    transition: background 80ms, color 80ms;
    flex-shrink: 0;
  }

  .goto-btn:hover {
    background: var(--bg-overlay);
    color: var(--text-primary);
  }
</style>
