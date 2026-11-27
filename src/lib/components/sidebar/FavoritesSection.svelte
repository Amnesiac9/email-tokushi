<script lang="ts">
  import FolderItem from './FolderItem.svelte';
  import { folderStore, UNIFIED_FOLDER } from '$lib/stores/folders.svelte';
  import { accountStore } from '$lib/stores/accounts.svelte';
  import { messageStore } from '$lib/stores/messages.svelte';
  import { untrack } from 'svelte';
  import { openFolder, openUnified } from './openFolder';
  import { contextMenu } from '$lib/stores/contextMenu.svelte';
  import { folderMenu, unifiedMenu } from '$lib/menus';
  import type { Folder } from '$lib/api';

  /** Every account's favorites, in account order. */
  const favorites = $derived(
    accountStore.accounts.flatMap(a => folderStore.getFavorites(a.id).map(folder => ({ account: a, folder })))
  );

  /** All Inboxes, when there's more than one account to combine. */
  const showUnified = $derived(accountStore.accounts.length > 1 && folderStore.unifiedAccounts.length > 0);
  const unifiedFolder: Folder = $derived({
    id: UNIFIED_FOLDER,
    name: 'All Inboxes',
    delimiter: null,
    special_use: 'Inbox',
    unread_count: folderStore.unifiedUnread,
  });

  // Reopen All Inboxes when the Inboxes it combines change (settings, or an
  // account's folders loading) — not on every unread-count refresh.
  const sourcesKey = $derived(folderStore.unifiedSources.map(s => `${s.account_id}/${s.folder_id}`).join('|'));
  $effect(() => {
    void sourcesKey;
    untrack(() => {
      if (folderStore.unified) messageStore.loadUnified(folderStore.unifiedSources);
    });
  });

  // ── Drag and drop: reorder favorites within an account; folders dragged
  //    in from an account become favorites ─────────────────────────────────
  let dropTarget = $state<{ accountId: string; id: string; pos: 'before' | 'after' } | null>(null);
  let dropHeader = $state(false);

  function startDrag(e: DragEvent, accountId: string, folderId: string) {
    folderStore.drag = { accountId, folderId, from: 'favorites' };
    e.dataTransfer!.effectAllowed = 'move';
    e.dataTransfer!.setData('text/plain', folderId);
  }

  function dragOver(e: DragEvent, accountId: string, folderId: string) {
    // Favorites are ordered within their account.
    if (folderStore.drag?.accountId !== accountId) return;
    e.preventDefault();
    e.dataTransfer!.dropEffect = 'move';
    dropHeader = false;
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    dropTarget = { accountId, id: folderId, pos: e.clientY < rect.top + rect.height / 2 ? 'before' : 'after' };
  }

  function drop(e: DragEvent, accountId: string, targetId: string) {
    e.preventDefault();
    const drag = folderStore.drag;
    if (!drag || drag.accountId !== accountId) return;
    let insertBefore: string | null = targetId;
    if (dropTarget?.pos === 'after') {
      const own = folderStore.getFavorites(accountId);
      insertBefore = own[own.findIndex(f => f.id === targetId) + 1]?.id ?? null;
    }
    if (!folderStore.isFavorite(accountId, drag.folderId)) folderStore.toggleFavorite(accountId, drag.folderId);
    if (insertBefore !== drag.folderId) folderStore.reorderFavorites(accountId, drag.folderId, insertBefore);
    dragEnd();
  }

  /** A folder dropped on the header joins Favorites at the end of its account's. */
  function headerDragOver(e: DragEvent) {
    if (folderStore.drag?.from !== 'account') return;
    e.preventDefault();
    e.dataTransfer!.dropEffect = 'move';
    dropTarget = null;
    dropHeader = true;
  }

  function headerDrop(e: DragEvent) {
    e.preventDefault();
    const drag = folderStore.drag;
    if (drag && !folderStore.isFavorite(drag.accountId, drag.folderId)) {
      folderStore.toggleFavorite(drag.accountId, drag.folderId);
    }
    dragEnd();
  }

  function dragEnd() {
    folderStore.drag = null;
    dropTarget = null;
    dropHeader = false;
  }

  function sectionLeave(e: DragEvent) {
    const related = e.relatedTarget as Node | null;
    if (!related || !(e.currentTarget as HTMLElement).contains(related)) {
      dropTarget = null;
      dropHeader = false;
    }
  }

  const isDropLine = (accountId: string, id: string, pos: 'before' | 'after') =>
    dropTarget?.accountId === accountId && dropTarget.id === id && dropTarget.pos === pos;
</script>

<div class="favorites" role="list" ondragleave={sectionLeave}>
  <div
    class="section-hdr"
    class:section-drop={dropHeader}
    role="group"
    ondragover={headerDragOver}
    ondrop={headerDrop}
  >
    <svg width="9" height="9" viewBox="0 0 24 24" fill="currentColor" stroke="none" style="opacity:0.5;flex-shrink:0">
      <polygon points="12 2 15.09 8.26 22 9.27 17 14.14 18.18 21.02 12 17.77 5.82 21.02 7 14.14 2 9.27 8.91 8.26 12 2"/>
    </svg>
    Favorites
  </div>

  {#if showUnified}
    <FolderItem
      folder={unifiedFolder}
      icon="inboxes"
      oncontextmenu={(e) => contextMenu.open(e, unifiedMenu())}
      title="Inboxes of {folderStore.unifiedAccounts.map(a => a.email).join(', ')}"
      active={folderStore.unified}
      draggable={false}
      onclick={openUnified}
    />
  {/if}

  {#each favorites as { account, folder } (`${account.id}/${folder.id}`)}
    {#if isDropLine(account.id, folder.id, 'before')}
      <div class="drop-line"></div>
    {/if}
    <FolderItem
      {folder}
      subtext={accountStore.label(account.id)}
      title={account.email}
      color={folderStore.getColor(account.id, folder.id)}
      oncontextmenu={(e) => contextMenu.open(e, folderMenu(account.id, folder))}
      active={folderStore.isActive(account.id, folder.id)}
      isFavorite={true}
      isDragging={folderStore.drag?.accountId === account.id && folderStore.drag.folderId === folder.id}
      onclick={() => openFolder(account.id, folder.id)}
      onToggleFavorite={() => folderStore.toggleFavorite(account.id, folder.id)}
      ondragstart={(e) => startDrag(e, account.id, folder.id)}
      ondragover={(e) => dragOver(e, account.id, folder.id)}
      ondrop={(e) => drop(e, account.id, folder.id)}
      ondragend={dragEnd}
    />
    {#if isDropLine(account.id, folder.id, 'after')}
      <div class="drop-line"></div>
    {/if}
  {/each}

  {#if favorites.length === 0 && !showUnified}
    <p class="section-empty">Star a folder to pin it here</p>
  {/if}
</div>

<style>
  .favorites {
    padding: 2px 0 8px;
    border-bottom: 1px solid var(--border-subtle);
    margin-bottom: 4px;
  }

  .section-hdr {
    display: flex;
    align-items: center;
    gap: 5px;
    padding: 8px 10px 3px 14px;
    font-size: 10px;
    font-weight: var(--weight-semibold);
    color: var(--text-tertiary);
    letter-spacing: 0.08em;
    text-transform: uppercase;
    user-select: none;
    border-radius: 4px;
    transition: background 80ms;
  }

  .section-hdr.section-drop {
    background: var(--accent-dim);
    color: var(--accent);
  }

  .section-empty {
    margin: 2px 14px 4px;
    font-size: var(--text-xs);
    color: var(--text-tertiary);
    font-style: italic;
    opacity: 0.6;
  }

  .drop-line {
    height: 2px;
    margin: 1px 8px;
    border-radius: 1px;
    background: var(--accent);
    pointer-events: none;
  }
</style>
