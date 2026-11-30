<script lang="ts">
  import { settingsStore } from '$lib/stores/settings.svelte';
  import { accountStore } from '$lib/stores/accounts.svelte';
  import { uiStore } from '$lib/stores/ui.svelte';
  import ProviderIcon from '$lib/components/ui/ProviderIcon.svelte';

  function setInUnified(accountId: string, included: boolean) {
    const excluded = settingsStore.general.unifiedExcluded.filter(id => id !== accountId);
    settingsStore.setGeneral({ unifiedExcluded: included ? excluded : [...excluded, accountId] });
  }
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
          {#each accountStore.mailAccounts as account}
            <option value={account.id}>{accountStore.name(account)}</option>
          {/each}
        </select>
      </div>
    </div>
  </section>

  {#if accountStore.mailAccounts.length > 1}
    <section class="setting-group">
      <h3 class="group-title">All Inboxes</h3>
      <p class="group-desc">Accounts whose Inbox appears in All Inboxes, at the top of Favorites.</p>
      {#each accountStore.mailAccounts as account (account.id)}
        <div class="setting-row">
          <div class="setting-info">
            <span class="setting-label">{accountStore.name(account)}</span>
          </div>
          <div class="setting-control">
            <label class="settings-toggle">
              <input
                type="checkbox"
                checked={!settingsStore.general.unifiedExcluded.includes(account.id)}
                onchange={(e) => setInUnified(account.id, (e.target as HTMLInputElement).checked)}
              />
              <span class="settings-toggle-track"></span>
            </label>
          </div>
        </div>
      {/each}
    </section>
  {/if}

  <section class="setting-group">
    <h3 class="group-title">Accounts</h3>
    {#if accountStore.accounts.length > 0}
      <p class="group-desc">The order here is the sidebar's (you can also drag accounts there).</p>
      {#each accountStore.accounts as account, i (account.id)}
        <div class="setting-row account-link-row">
          <div class="setting-info">
            <ProviderIcon provider={account.provider} size={18} />
            <span class="setting-label">{accountStore.name(account)}</span>
          </div>
          <div class="order-btns">
            <button
              class="order-btn"
              title="Move up"
              aria-label="Move {accountStore.name(account)} up"
              disabled={i === 0}
              onclick={() => accountStore.move(account.id, -1)}
            >
              <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5"><path d="M18 15l-6-6-6 6"/></svg>
            </button>
            <button
              class="order-btn"
              title="Move down"
              aria-label="Move {accountStore.name(account)} down"
              disabled={i === accountStore.accounts.length - 1}
              onclick={() => accountStore.move(account.id, 1)}
            >
              <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5"><path d="M6 9l6 6 6-6"/></svg>
            </button>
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
    {/if}
    <div class="add-row">
      <button class="add-btn" type="button" onclick={() => uiStore.openAddAccount()}>
        <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" aria-hidden="true">
          <path d="M12 5v14M5 12h14" />
        </svg>
        Add account
      </button>
    </div>
  </section>
</div>

<style>
  @import '../settings-shared.css';

  .account-link-row {
    gap: 12px;
  }

  .add-row {
    padding-top: 12px;
  }

  .add-btn {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    padding: 6px 12px;
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    background: transparent;
    color: var(--text-secondary);
    font: inherit;
    font-size: var(--text-sm);
    cursor: pointer;
  }

  .add-btn:hover {
    background: var(--bg-overlay);
    color: var(--text-primary);
  }

  .account-link-row .setting-info {
    flex-direction: row;
    align-items: center;
    gap: 10px;
  }


  .group-desc {
    margin: -4px 0 6px;
    font-size: var(--text-xs);
    color: var(--text-tertiary);
  }

  .order-btns {
    display: flex;
    gap: 2px;
    margin-left: auto;
  }

  .order-btn {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 24px;
    height: 24px;
    border: 1px solid var(--border-muted);
    border-radius: 5px;
    background: transparent;
    color: var(--text-secondary);
    cursor: pointer;
  }

  .order-btn:hover:not(:disabled) {
    background: var(--bg-overlay);
    color: var(--text-primary);
  }

  .order-btn:disabled {
    opacity: 0.35;
    cursor: default;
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
