<script lang="ts">
  import { messageFlagsStore } from '$lib/stores/messageFlags.svelte';
  import { untrack } from 'svelte';
  import FolderTree from './FolderTree.svelte';
  import FavoritesSection from './FavoritesSection.svelte';
  import { contextMenu } from '$lib/stores/contextMenu.svelte';
  import { accountMenu } from '$lib/menus';
  import { accountStore } from '$lib/stores/accounts.svelte';
  import { folderStore } from '$lib/stores/folders.svelte';
  import { uiStore } from '$lib/stores/ui.svelte';
  import { draftStore } from '$lib/stores/draft.svelte';
  import { settingsStore } from '$lib/stores/settings.svelte';
  import { syncStore } from '$lib/stores/sync.svelte';
  import { messageStore } from '$lib/stores/messages.svelte';
  import AddAccountModal from '$lib/components/accounts/AddAccountModal.svelte';
  import UpdateNotice from './UpdateNotice.svelte';
  import { followRenames } from '$lib/folderActions';
  import type { Account } from '$lib/api';

  let showAddAccount = $state(false);

  function openNewEmail() {
    // All Inboxes spans accounts: new mail comes from the default one.
    const accountId = folderStore.unified
      ? (settingsStore.defaultAccountId ?? accountStore.activeAccountId)
      : (accountStore.activeAccountId ?? settingsStore.defaultAccountId);
    if (!accountId) return;
    draftStore.openNew(accountId);
  }

  // ── Each account's folders (Favorites needs them all) ────────────────────
  const started = new Set<string>();
  $effect(() => {
    for (const a of accountStore.accounts) {
      if (started.has(a.id)) continue;
      started.add(a.id);
      if (!folderStore.folderCache[a.id]) folderStore.load(a.id);
      // Outlook categories → tag names and colours (All Inboxes shows every account's).
      messageFlagsStore.loadServerTagDefs(a.id);
    }
  });

  /** An account's non-favorite folders are shown (its chevron; saved per account). */
  const isOpen = (accountId: string) => folderStore.isMoreExpanded(accountId);

  function toggleAccount(accountId: string) {
    folderStore.toggleMoreExpanded(accountId);
    if (!folderStore.folderCache[accountId]) folderStore.load(accountId);
  }

  async function onAccountAdded(account: Account) {
    showAddAccount = false;
    accountStore.addAccount(account);
    await syncStore.addAccount(account.id);
    await folderStore.load(account.id);
    messageFlagsStore.loadServerTagDefs(account.id);
  }

  $effect(() => {
    const id = accountStore.activeAccountId;
    if (!id) return;
    untrack(() => folderStore.load(id).then(() => openDefaultFolder(id)));
  });

  /** Show the Inbox if the open folder doesn't belong to this account. */
  function openDefaultFolder(accountId: string) {
    if (folderStore.unified || accountStore.activeAccountId !== accountId) return;
    const folders = folderStore.getFolders(accountId);
    if (folders.some(f => f.id === folderStore.activeFolder)) {
      if (messageStore.messages.length === 0) messageStore.load(accountId, folderStore.activeFolder);
      return;
    }
    const inbox = folderStore.findSpecial(accountId, 'Inbox') ?? folders.find(f => f.id.toLowerCase() === 'inbox');
    if (!inbox) return;
    folderStore.setActive(inbox.id);
    messageStore.clear();
    messageStore.load(accountId, inbox.id);
  }

  // A new account's folders arrive with its first sync.  Renamed folders
  // keep their settings (before the new list would drop the old ids).
  syncStore.onFoldersChanged(({ account_id, renamed }) => {
    followRenames(account_id, renamed ?? []);
    folderStore.load(account_id).then(() => openDefaultFolder(account_id));
  });

  // ── Reordering accounts (drag a header) ──────────────────────────────────
  let draggingAccount = $state<string | null>(null);
  let accountDrop = $state<{ id: string; pos: 'before' | 'after' } | null>(null);

  function accountDragStart(e: DragEvent, id: string) {
    draggingAccount = id;
    e.dataTransfer!.effectAllowed = 'move';
    e.dataTransfer!.setData('text/plain', id);
  }

  function accountDragOver(e: DragEvent, id: string) {
    if (!draggingAccount) return;
    e.preventDefault();
    e.dataTransfer!.dropEffect = 'move';
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    accountDrop = { id, pos: e.clientY < rect.top + rect.height / 2 ? 'before' : 'after' };
  }

  function accountDropOn(e: DragEvent, id: string) {
    e.preventDefault();
    const from = draggingAccount;
    if (from && accountDrop) {
      const i = accountStore.accounts.findIndex(a => a.id === id);
      const before = accountDrop.pos === 'before' ? id : (accountStore.accounts[i + 1]?.id ?? null);
      if (before !== from) accountStore.reorder(from, before);
    }
    accountDragEnd();
  }

  function accountDragEnd() {
    draggingAccount = null;
    accountDrop = null;
  }
</script>

<!-- ── Sidebar header ──────────────────────────────────────────────────────── -->
<div class="sidebar-toolbar">
  <span class="sidebar-title">Mailboxes</span>
  <div class="toolbar-actions">
    <button
      class="icon-btn compose-btn"
      title="New email"
      onclick={openNewEmail}
      disabled={!accountStore.activeAccountId && !settingsStore.defaultAccountId}
    >
      <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
        <path d="M11 4H4a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-7"/>
        <path d="M18.5 2.5a2.121 2.121 0 0 1 3 3L12 15l-4 1 1-4 9.5-9.5z"/>
      </svg>
    </button>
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
</div>

<!-- ── Account list ────────────────────────────────────────────────────────── -->
<div class="account-list">

  {#if accountStore.accounts.length > 0}
    <FavoritesSection />
  {/if}

  {#each accountStore.accounts as account (account.id)}
    {@const isExpanded = isOpen(account.id)}
    {@const loading    = folderStore.folderLoadingCache[account.id] ?? false}
    {@const folders    = folderStore.folderCache[account.id] ?? []}

    <div
      class="account-section"
      class:acct-dragging={draggingAccount === account.id}
      class:drop-before={accountDrop?.id === account.id && accountDrop.pos === 'before'}
      class:drop-after={accountDrop?.id === account.id && accountDrop.pos === 'after'}
      role="listitem"
      ondragover={(e) => accountDragOver(e, account.id)}
      ondrop={(e) => accountDropOn(e, account.id)}
    >
      <div
        class="account-header-row"
        draggable="true"
        role="group"
        title="Drag to reorder accounts"
        ondragstart={(e) => accountDragStart(e, account.id)}
        ondragend={accountDragEnd}
        oncontextmenu={(e) => contextMenu.open(e, accountMenu(account.id))}
      >
        <button
          class="account-header"
          class:is-active={!folderStore.unified && account.id === accountStore.activeAccountId}
          onclick={() => toggleAccount(account.id)}
          title={account.email}
        >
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
        <!-- Sync spinner: visible while syncing -->
        {#if syncStore.isSyncing(account.id)}
          <span class="acct-sync-spinner" title="Syncing…" aria-label="Syncing">
            <svg class="spin" width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round">
              <path d="M21 12a9 9 0 1 1-9-9"/>
            </svg>
          </span>
        {:else if syncStore.hasError(account.id)}
          <!-- Error dot: visible when last sync failed -->
          <span
            class="acct-sync-error"
            title={[syncStore.getError(account.id) ?? 'Sync error', syncStore.lastSyncedLabel(account.id)].filter(Boolean).join('\n')}
            aria-label="Sync error"
          >●</span>
        {/if}

        <!-- Manual sync button: visible on hover when not already syncing -->
        <button
          class="acct-sync-btn"
          class:hidden={syncStore.isSyncing(account.id)}
          title={['Sync now', syncStore.lastSyncedLabel(account.id)].filter(Boolean).join(' · ')}
          aria-label="Sync now"
          disabled={syncStore.isSyncing(account.id)}
          onclick={(e) => { e.stopPropagation(); syncStore.triggerSync(account.id); }}
        >
          <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round">
            <polyline points="23 4 23 10 17 10"/>
            <polyline points="1 20 1 14 7 14"/>
            <path d="M3.51 9a9 9 0 0 1 14.85-3.36L23 10M1 14l4.64 4.36A9 9 0 0 0 20.49 15"/>
          </svg>
        </button>

        <!-- Account settings gear — replaces trash icon -->
        <button
          class="acct-settings-btn"
          title="Account settings"
          onclick={(e) => { e.stopPropagation(); uiStore.openSettings({ type: 'account', accountId: account.id }); }}
          aria-label="Account settings"
        >
          <svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
            <circle cx="12" cy="12" r="3"/>
            <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 0 1-2.83-2.83l.06-.06A1.65 1.65 0 0 0 4.68 15a1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 2.83-2.83l.06.06A1.65 1.65 0 0 0 9 4.68a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 0 1 2.83 2.83l-.06.06A1.65 1.65 0 0 0 19.4 9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"/>
          </svg>
        </button>
      </div>

      {#if isExpanded}
        {#if loading && folders.length === 0}
          <div class="acct-loading">Loading…</div>
        {:else}
          <FolderTree accountId={account.id} />
        {/if}
      {/if}
    </div>
  {/each}

  {#if accountStore.accounts.length === 0}
    <p class="no-accounts">No accounts yet.<br>Add one below.</p>
  {/if}

</div>

<!-- ── Footer: settings + add account ─────────────────────────────────────── -->
<div class="sidebar-footer">
  <UpdateNotice />
  <div class="footer-actions">
    <button
      class="icon-btn settings-cog-btn"
      title="Settings"
      onclick={() => uiStore.openSettings()}
    >
      <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
        <circle cx="12" cy="12" r="3"/>
        <path d="M19.4 15a1.65 1.65 0 0 0 .33 1.82l.06.06a2 2 0 0 1-2.83 2.83l-.06-.06a1.65 1.65 0 0 0-1.82-.33 1.65 1.65 0 0 0-1 1.51V21a2 2 0 0 1-4 0v-.09A1.65 1.65 0 0 0 9 19.4a1.65 1.65 0 0 0-1.82.33l-.06.06a2 2 0 0 1-2.83-2.83l.06-.06A1.65 1.65 0 0 0 4.68 15a1.65 1.65 0 0 0-1.51-1H3a2 2 0 0 1 0-4h.09A1.65 1.65 0 0 0 4.6 9a1.65 1.65 0 0 0-.33-1.82l-.06-.06a2 2 0 0 1 2.83-2.83l.06.06A1.65 1.65 0 0 0 9 4.68a1.65 1.65 0 0 0 1-1.51V3a2 2 0 0 1 4 0v.09a1.65 1.65 0 0 0 1 1.51 1.65 1.65 0 0 0 1.82-.33l.06-.06a2 2 0 0 1 2.83 2.83l-.06.06A1.65 1.65 0 0 0 19.4 9a1.65 1.65 0 0 0 1.51 1H21a2 2 0 0 1 0 4h-.09a1.65 1.65 0 0 0-1.51 1z"/>
      </svg>
    </button>
    <button
      class="add-account-btn"
      onclick={() => (showAddAccount = true)}
      type="button"
    >
      <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
        <path d="M12 5v14M5 12h14"/>
      </svg>
      Add account
    </button>
  </div>
</div>

<AddAccountModal open={showAddAccount} onclose={() => (showAddAccount = false)} onadded={onAccountAdded} />

<style>
  /* ── Reordering accounts ── */
  .account-section.acct-dragging { opacity: 0.4; }
  .account-section.drop-before { box-shadow: inset 0 2px 0 var(--accent); }
  .account-section.drop-after  { box-shadow: inset 0 -2px 0 var(--accent); }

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

  .toolbar-actions {
    display: flex;
    align-items: center;
    gap: 2px;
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
  .icon-btn:disabled {
    opacity: 0.35;
    cursor: not-allowed;
  }

  .compose-btn:not(:disabled):hover {
    background: var(--accent-dim);
    color: var(--accent);
  }

  /* ── Account list (scrollable) ── */
  .account-list {
    flex: 1;
    overflow-y: auto;
    overflow-x: hidden;
    padding: 6px 0 4px;
  }

  /* ── Individual account section ── */
  .account-header-row {
    display: flex;
    align-items: center;
    padding-right: 4px;
  }

  .account-header {
    display: flex;
    align-items: center;
    gap: 7px;
    flex: 1;
    min-width: 0;
    padding: 4px 4px 4px 8px;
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

  .acct-settings-btn {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 22px;
    height: 22px;
    border: none;
    border-radius: 4px;
    background: transparent;
    color: var(--text-tertiary);
    cursor: pointer;
    padding: 0;
    flex-shrink: 0;
    opacity: 0;
    transition: opacity 80ms, background 80ms, color 80ms;
  }
  .account-header-row:hover .acct-settings-btn {
    opacity: 1;
  }
  .acct-settings-btn:hover {
    background: var(--bg-overlay);
    color: var(--text-secondary);
  }

  /* Sync spinner */
  .acct-sync-spinner {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 18px;
    height: 18px;
    flex-shrink: 0;
    color: var(--accent);
  }

  .spin {
    animation: spin 1s linear infinite;
  }

  @keyframes spin {
    from { transform: rotate(0deg); }
    to   { transform: rotate(360deg); }
  }

  /* Error dot */
  .acct-sync-error {
    font-size: 8px;
    color: var(--color-error);
    flex-shrink: 0;
    line-height: 1;
    cursor: default;
  }

  /* Manual sync button */
  .acct-sync-btn {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 22px;
    height: 22px;
    border: none;
    border-radius: 4px;
    background: transparent;
    color: var(--text-tertiary);
    cursor: pointer;
    padding: 0;
    flex-shrink: 0;
    opacity: 0;
    transition: opacity 80ms, background 80ms, color 80ms;
  }
  .acct-sync-btn.hidden { visibility: hidden; }
  .account-header-row:hover .acct-sync-btn:not(.hidden) {
    opacity: 1;
  }
  .acct-sync-btn:hover:not(:disabled) {
    background: var(--bg-overlay);
    color: var(--text-secondary);
  }
  .acct-sync-btn:disabled { cursor: default; }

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

  .footer-actions {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .settings-cog-btn {
    flex-shrink: 0;
    width: 32px;
    height: 32px;
    border-radius: 6px;
    border: 1px solid var(--border-muted);
  }

  .settings-cog-btn:hover {
    background: var(--bg-overlay);
    color: var(--text-secondary);
    border-color: var(--border-muted);
  }

  .add-account-btn {
    flex: 1;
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
