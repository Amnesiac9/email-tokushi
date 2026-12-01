<script lang="ts">
  import FolderItem from './FolderItem.svelte';
  import { favoriteKey, folderStore, parseFavoriteKey, UNIFIED_FOLDER } from '$lib/stores/folders.svelte';
  import { flip } from 'svelte/animate';
  import { cubicOut } from 'svelte/easing';
  import { accountStore } from '$lib/stores/accounts.svelte';
  import { messageStore } from '$lib/stores/messages.svelte';
  import { untrack } from 'svelte';
  import { openFolder, openUnified } from './openFolder';
  import { contextMenu } from '$lib/stores/contextMenu.svelte';
  import { folderMenu, unifiedMenu } from '$lib/menus';
  import type { Folder } from '$lib/api';

  /**
   * The order shown: while a folder is dragged over Favorites, with it moved
   * to where it would land (rows slide out of its way); otherwise the saved
   * order.
   */
  let preview = $state<string[] | null>(null);
  const order = $derived(preview ?? folderStore.favoriteKeys);

  /** Favorites with their accounts and folders (ones not loaded yet are skipped). */
  const favorites = $derived(order.flatMap(key => {
    const { accountId, folderId } = parseFavoriteKey(key);
    const account = accountStore.accounts.find(a => a.id === accountId);
    const folder = folderStore.getFolders(accountId).find(f => f.id === folderId);
    return account && folder ? [{ key, account, folder }] : [];
  }));

  /** All Inboxes, when there's more than one account to combine. */
  const showUnified = $derived(accountStore.mailAccounts.length > 1 && folderStore.unifiedAccounts.length > 0);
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

  // ── Drag and drop: arrange Favorites freely (across accounts); folders
  //    dragged in from an account become favorites ─────────────────────────
  let dropHeader = $state(false);

  /** The dragged folder's key, if a folder is being dragged. */
  const dragKey = $derived(folderStore.drag ? favoriteKey(folderStore.drag.accountId, folderStore.drag.folderId) : null);

  function startDrag(e: DragEvent, accountId: string, folderId: string) {
    folderStore.drag = { accountId, folderId, from: 'favorites' };
    e.dataTransfer!.effectAllowed = 'move';
    e.dataTransfer!.setData('text/plain', folderId);
  }

  /** Move the dragged folder next to the row under the pointer. */
  function rowDragOver(e: DragEvent, key: string) {
    const drag = dragKey;
    if (!drag) return;
    e.preventDefault();
    e.dataTransfer!.dropEffect = 'move';
    dropHeader = false;
    if (key === drag) return;
    const base = preview ?? folderStore.favoriteKeys;
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const upper = e.clientY < rect.top + rect.height / 2;
    const from = base.indexOf(drag);
    const to = base.indexOf(key);
    // A row swaps once the pointer passes its middle, so the row sliding
    // away under the pointer doesn't swap straight back.
    if (from !== -1 && ((from < to && upper) || (from > to && !upper))) return;
    const list = base.filter(k => k !== drag);
    const after = from === -1 ? !upper : from < to;
    list.splice(list.indexOf(key) + (after ? 1 : 0), 0, drag);
    if (list.length !== base.length || list.some((k, i) => k !== base[i])) preview = list;
  }

  /** The header puts the dragged folder first. */
  function headerDragOver(e: DragEvent) {
    const drag = dragKey;
    if (!drag) return;
    e.preventDefault();
    e.dataTransfer!.dropEffect = 'move';
    dropHeader = true;
    const base = preview ?? folderStore.favoriteKeys;
    if (base[0] !== drag) preview = [drag, ...base.filter(k => k !== drag)];
  }

  /** Gaps between rows accept the drop too (where the preview shows it). */
  function sectionDragOver(e: DragEvent) {
    if (dragKey && preview) e.preventDefault();
  }

  function drop(e: DragEvent) {
    e.preventDefault();
    const drag = folderStore.drag;
    const arranged = preview;
    if (drag && arranged) {
      if (!folderStore.isFavorite(drag.accountId, drag.folderId)) folderStore.toggleFavorite(drag.accountId, drag.folderId);
      folderStore.setFavoriteOrder(arranged);
    }
    dragEnd();
  }

  function dragEnd() {
    folderStore.drag = null;
    preview = null;
    dropHeader = false;
  }

  /** A folder dragged in from an account and back out isn't added. */
  function sectionLeave(e: DragEvent) {
    // Moving between rows fires this too (WebKit gives no relatedTarget).
    const r = (e.currentTarget as HTMLElement).getBoundingClientRect();
    if (e.clientX > r.left && e.clientX < r.right && e.clientY > r.top && e.clientY < r.bottom) return;
    dropHeader = false;
    if (folderStore.drag?.from === 'account') preview = null;
  }
</script>

<div
  class="favorites"
  role="list"
  ondragover={sectionDragOver}
  ondrop={drop}
  ondragleave={sectionLeave}
>
  <div
    class="section-hdr"
    class:section-drop={dropHeader}
    role="group"
    ondragover={headerDragOver}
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
      title="Inboxes of {folderStore.unifiedAccounts.map(a => accountStore.name(a)).join(', ')}"
      active={folderStore.unified}
      draggable={false}
      onclick={openUnified}
    />
  {/if}

  {#each favorites as { key, account, folder } (key)}
    <div class="fav-row" role="listitem" animate:flip={{ duration: 180, easing: cubicOut }} ondragover={(e) => rowDragOver(e, key)}>
      <FolderItem
        {folder}
        subtext={accountStore.label(account.id)}
        title={account.email}
        color={folderStore.getColor(account.id, folder.id)}
        oncontextmenu={(e) => contextMenu.open(e, folderMenu(account.id, folder, { inFavorites: true }))}
        active={folderStore.isActive(account.id, folder.id)}
        isFavorite={true}
        isDragging={dragKey === key}
        onclick={() => openFolder(account.id, folder.id)}
        onToggleFavorite={() => folderStore.toggleFavorite(account.id, folder.id)}
        ondragstart={(e) => startDrag(e, account.id, folder.id)}
        ondragend={dragEnd}
      />
    </div>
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
    font-size: calc(10px * var(--text-scale));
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

</style>
