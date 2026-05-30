<script lang="ts">
  import { untrack } from 'svelte';
  import FolderTree from './FolderTree.svelte';
  import { accountStore } from '$lib/stores/accounts.svelte';
  import { folderStore } from '$lib/stores/folders.svelte';
  import { uiStore } from '$lib/stores/ui.svelte';
  import { startOAuth } from '$lib/utils/tauri';

  let oauthLoading = $state(false);
  let oauthError   = $state<string | null>(null);

  // Which accounts have their folder sections expanded.
  let expanded = $state<Record<string, boolean>>({});

  function toggleAccount(accountId: string) {
    if (expanded[accountId]) {
      expanded[accountId] = false;
    } else {
      expanded[accountId] = true;
      // Lazy-load folders on first expand
      if (!folderStore.folderCache[accountId]) {
        folderStore.load(accountId);
      }
    }
  }

  async function addMicrosoftAccount() {
    oauthLoading = true;
    oauthError   = null;
    try {
      const account = await startOAuth();
      accountStore.addAccount(account);
      expanded[account.id] = true;
      await folderStore.load(account.id);
    } catch (e) {
      oauthError = String(e);
    } finally {
      oauthLoading = false;
    }
  }

  // Auto-expand the active account and load its folders when it first appears.
  // untrack() prevents reading `expanded` from becoming a dependency of this
  // effect — otherwise collapsing an account (setting expanded[id] = false)
  // would immediately re-trigger the effect and re-expand it.
  $effect(() => {
    const id = accountStore.activeAccountId;
    if (!id) return;
    untrack(() => {
      if (!expanded[id]) expanded[id] = true;
    });
    folderStore.load(id);
  });
</script>

<!-- ── Sidebar header ──────────────────────────────────────────────────────── -->
<div class="sidebar-toolbar">
  <span class="sidebar-title">Mailboxes</span>
  <button
    class="icon-btn"
    title="Collapse sidebar"
    onclick={() => uiStore.toggleSidebar()}
  >
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
      <path d="M15 18l-6-6 6-6"/>
    </svg>
  </button>
</div>

<!-- ── Account list ────────────────────────────────────────────────────────── -->
<div class="account-list">

  {#each accountStore.accounts as account (account.id)}
    {@const isExpanded = expanded[account.id] ?? false}
    {@const loading    = folderStore.folderLoadingCache[account.id] ?? false}
    {@const folders    = folderStore.folderCache[account.id] ?? []}

    <div class="account-section">
      <!-- Collapsible account header -->
      <button
        class="account-header"
        class:is-active={account.id === accountStore.activeAccountId}
        onclick={() => toggleAccount(account.id)}
        title={account.email}
      >
        <!-- Avatar circle with first letter -->
        <span class="acct-avatar">{account.email[0].toUpperCase()}</span>
        <span class="acct-email">{account.email}</span>
        <svg
          width="10" height="10" viewBox="0 0 24 24" fill="none"
          stroke="currentColor" stroke-width="2.5"
          class="acct-chevron"
          style:transform={isExpanded ? 'rotate(0deg)' : 'rotate(-90deg)'}
        >
          <path d="M6 9l6 6 6-6"/>
        </svg>
      </button>

      {#if isExpanded}
        {#if loading && folders.length === 0}
          <div class="acct-loading">Loading…</div>
        {:else}
          <FolderTree accountId={account.id} {folders} />
        {/if}
      {/if}
    </div>
  {/each}

  {#if accountStore.accounts.length === 0}
    <p class="no-accounts">No accounts yet.<br>Add one below.</p>
  {/if}

</div>

<!-- ── Footer: add account ────────────────────────────────────────────────── -->
<div class="sidebar-footer">
  {#if oauthError}
    <p class="oauth-error">{oauthError}</p>
  {/if}
  <button
    class="add-account-btn"
    onclick={addMicrosoftAccount}
    disabled={oauthLoading}
    type="button"
  >
    {#if oauthLoading}
      <span style="opacity:0.6">Connecting…</span>
    {:else}
      <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
        <path d="M12 5v14M5 12h14"/>
      </svg>
      Add account
    {/if}
  </button>
</div>

<style>
  /* ── Toolbar header ── */
  .sidebar-toolbar {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 0 6px 0 12px;
    height: 40px;
    flex-shrink: 0;
    border-bottom: 1px solid var(--border-subtle);
  }

  .sidebar-title {
    font-size: 10px;
    font-weight: var(--weight-semibold);
    color: var(--text-tertiary);
    letter-spacing: 0.08em;
    text-transform: uppercase;
  }

  .icon-btn {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 26px;
    height: 26px;
    border: none;
    border-radius: 4px;
    background: transparent;
    color: var(--text-tertiary);
    cursor: pointer;
    padding: 0;
    flex-shrink: 0;
    transition: background 80ms, color 80ms;
  }
  .icon-btn:hover {
    background: var(--bg-overlay);
    color: var(--text-secondary);
  }

  /* ── Account list (scrollable) ── */
  .account-list {
    flex: 1;
    overflow-y: auto;
    overflow-x: hidden;
    padding: 6px 0 4px;
  }

  /* ── Individual account section ── */
  .account-header {
    display: flex;
    align-items: center;
    gap: 7px;
    width: 100%;
    padding: 4px 8px 4px 8px;
    border: none;
    background: transparent;
    cursor: pointer;
    text-align: left;
    color: var(--text-primary);
    font-family: var(--font-sans);
    border-radius: 5px;
    transition: background 80ms;
  }
  .account-header:hover { background: var(--bg-overlay); }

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
    line-height: 1;
  }

  .acct-email {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
    font-size: var(--text-xs);
    font-weight: var(--weight-medium);
  }

  .acct-chevron {
    flex-shrink: 0;
    color: var(--text-tertiary);
    transition: transform 150ms;
  }

  .acct-loading {
    padding: 4px 14px 6px;
    font-size: var(--text-xs);
    color: var(--text-tertiary);
    opacity: 0.6;
  }

  .no-accounts {
    margin: 20px 12px;
    font-size: var(--text-xs);
    color: var(--text-tertiary);
    text-align: center;
    line-height: 1.6;
  }

  /* ── Footer ── */
  .sidebar-footer {
    padding: 8px;
    border-top: 1px solid var(--border-subtle);
    flex-shrink: 0;
  }

  .oauth-error {
    margin: 0 0 8px;
    font-size: var(--text-xs);
    color: var(--color-error);
    word-break: break-word;
  }

  .add-account-btn {
    width: 100%;
    padding: 7px 10px;
    border-radius: 6px;
    border: 1px solid var(--border-muted);
    background: transparent;
    color: var(--text-secondary);
    font-size: var(--text-sm);
    cursor: pointer;
    font-family: inherit;
    display: flex;
    align-items: center;
    gap: 6px;
    justify-content: center;
    transition: background 80ms, color 80ms;
  }
  .add-account-btn:hover:not(:disabled) {
    background: var(--bg-overlay);
    color: var(--text-primary);
  }
  .add-account-btn:disabled { opacity: 0.5; cursor: not-allowed; }
</style>
