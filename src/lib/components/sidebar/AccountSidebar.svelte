<script lang="ts">
  import FolderTree from './FolderTree.svelte';
  import { accountStore } from '$lib/stores/accounts.svelte';
  import { folderStore } from '$lib/stores/folders.svelte';
  import { uiStore } from '$lib/stores/ui.svelte';
  import { startOAuth } from '$lib/utils/tauri';

  let oauthLoading = $state(false);
  let oauthError = $state<string | null>(null);
  let foldersExpanded = $state(true);

  async function addMicrosoftAccount() {
    oauthLoading = true;
    oauthError = null;
    try {
      const account = await startOAuth();
      accountStore.addAccount(account);
      await folderStore.load(account.id);
    } catch (e) {
      oauthError = String(e);
    } finally {
      oauthLoading = false;
    }
  }

  $effect(() => {
    const id = accountStore.activeAccountId;
    if (id) folderStore.load(id);
  });
</script>

<div class="sidebar-toolbar">
  <!-- Account name is the collapse toggle for the folder list -->
  <button
    class="account-toggle"
    onclick={() => foldersExpanded = !foldersExpanded}
    title={foldersExpanded ? 'Collapse folders' : 'Expand folders'}
  >
    <span class="account-name">
      {accountStore.activeAccount?.email ?? 'Tokushi'}
    </span>
    <svg
      width="10" height="10" viewBox="0 0 24 24" fill="none"
      stroke="currentColor" stroke-width="2.5"
      style="flex-shrink:0;transition:transform 150ms;transform:{foldersExpanded ? 'rotate(0deg)' : 'rotate(-90deg)'}"
    >
      <path d="M6 9l6 6 6-6"/>
    </svg>
  </button>

  <button class="icon-btn" title="Collapse sidebar" onclick={() => uiStore.toggleSidebar()}>
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
      <path d="M9 18l6-6-6-6"/>
    </svg>
  </button>
</div>

{#if foldersExpanded}
  <FolderTree />
{:else}
  <div style="flex:1"></div>
{/if}

<div style="padding:8px;border-top:1px solid var(--border-subtle);flex-shrink:0">
  {#if oauthError}
    <div style="font-size:var(--text-xs);color:var(--color-error);padding:4px 6px 8px">{oauthError}</div>
  {/if}
  <button
    style="
      width:100%;padding:7px 10px;border-radius:6px;border:1px solid var(--border-muted);
      background:transparent;color:var(--text-secondary);font-size:var(--text-sm);
      cursor:pointer;transition:background 80ms,color 80ms;font-family:inherit;
      display:flex;align-items:center;gap:6px;justify-content:center;
    "
    onclick={addMicrosoftAccount}
    disabled={oauthLoading}
    type="button"
  >
    {#if oauthLoading}
      <span style="opacity:0.6">Connecting...</span>
    {:else}
      <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
        <path d="M12 5v14M5 12h14"/>
      </svg>
      Add account
    {/if}
  </button>
</div>

<style>
  .account-toggle {
    display: flex;
    align-items: center;
    gap: 5px;
    flex: 1;
    min-width: 0;
    background: transparent;
    border: none;
    cursor: pointer;
    padding: 0 2px;
    color: var(--text-primary);
    border-radius: 4px;
    transition: background 80ms;
  }

  .account-toggle:hover {
    background: var(--bg-overlay);
  }
</style>
