<script lang="ts">
  import FolderItem from './FolderItem.svelte';
  import { folderStore } from '$lib/stores/folders.svelte';
  import { contextMenu } from '$lib/stores/contextMenu.svelte';
  import { folderMenu } from '$lib/menus';
  import { openFolder } from './openFolder';
  import { parentPath } from '$lib/folderActions';
  import type { Folder } from '$lib/api';

  /**
   * All of an account's folders: its favorites first (as in Favorites), then
   * the rest.  Subfolders show the folder they're in after their name.
   */
  let { accountId }: { accountId: string } = $props();

  const favorites = $derived(folderStore.getFavorites(accountId));
  const others    = $derived(folderStore.getMore(accountId));

  // ── Drag and drop within the account: reorder favorites or the rest; moving
  //    across the two stars / unstars (a favorite dragged in from the top too) ──
  let dropTarget = $state<{ id: string; pos: 'before' | 'after' } | null>(null);

  function startDrag(e: DragEvent, folderId: string) {
    folderStore.drag = { accountId, folderId, from: 'account' };
    e.dataTransfer!.effectAllowed = 'move';
    e.dataTransfer!.setData('text/plain', folderId);
  }

  function dragOver(e: DragEvent, folderId: string) {
    if (folderStore.drag?.accountId !== accountId) return;
    e.preventDefault();
    e.dataTransfer!.dropEffect = 'move';
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    dropTarget = { id: folderId, pos: e.clientY < rect.top + rect.height / 2 ? 'before' : 'after' };
  }

  function drop(e: DragEvent, target: Folder) {
    e.preventDefault();
    const drag = folderStore.drag;
    if (!drag || drag.accountId !== accountId) return;
    const toFavorites = folderStore.isFavorite(accountId, target.id);
    const list = toFavorites ? favorites : others;
    let insertBefore: string | null = target.id;
    if (dropTarget?.pos === 'after') insertBefore = list[list.findIndex(f => f.id === target.id) + 1]?.id ?? null;
    if (folderStore.isFavorite(accountId, drag.folderId) !== toFavorites) {
      folderStore.toggleFavorite(accountId, drag.folderId);
    }
    if (insertBefore !== drag.folderId) {
      if (toFavorites) folderStore.reorderFavorites(accountId, drag.folderId, insertBefore);
      else folderStore.reorderMore(accountId, drag.folderId, insertBefore);
    }
    dragEnd();
  }

  function dragEnd() {
    folderStore.drag = null;
    dropTarget = null;
  }

  function treeLeave(e: DragEvent) {
    const related = e.relatedTarget as Node | null;
    if (!related || !(e.currentTarget as HTMLElement).contains(related)) dropTarget = null;
  }
</script>

<div class="folder-tree" role="list" ondragleave={treeLeave}>
  {#each [...favorites, ...others] as folder, i (folder.id)}
    {@const favorite = i < favorites.length}
    {#if dropTarget?.id === folder.id && dropTarget.pos === 'before'}
      <div class="drop-line"></div>
    {/if}
    {#if i === favorites.length && i > 0}
      <div class="favorites-end"></div>
    {/if}
    <FolderItem
      {folder}
      subtext={folder.system ? undefined : (parentPath(folder) ?? undefined)}
      title={parentPath(folder) ? folder.name : undefined}
      color={folderStore.getColor(accountId, folder.id)}
      active={folderStore.isActive(accountId, folder.id)}
      isFavorite={favorite}
      isDragging={folderStore.drag?.accountId === accountId && folderStore.drag.folderId === folder.id}
      onclick={() => openFolder(accountId, folder.id)}
      onToggleFavorite={() => folderStore.toggleFavorite(accountId, folder.id)}
      oncontextmenu={(e) => contextMenu.open(e, folderMenu(accountId, folder))}
      ondragstart={(e) => startDrag(e, folder.id)}
      ondragover={(e) => dragOver(e, folder.id)}
      ondrop={(e) => drop(e, folder)}
      ondragend={dragEnd}
    />
    {#if dropTarget?.id === folder.id && dropTarget.pos === 'after'}
      <div class="drop-line"></div>
    {/if}
  {/each}
</div>

<style>
  .folder-tree {
    padding: 2px 0 6px;
  }

  /* Between the account's favorites and its other folders. */
  .favorites-end {
    height: 1px;
    margin: 3px 14px;
    background: var(--border-subtle);
  }

  /* ── Drop indicator line ── */
  .drop-line {
    height: 2px;
    margin: 1px 8px;
    border-radius: 1px;
    background: var(--accent);
    pointer-events: none;
  }
</style>
