<script lang="ts">
  import FolderItem from './FolderItem.svelte';
  import { folderStore } from '$lib/stores/folders.svelte';
  import { messageStore } from '$lib/stores/messages.svelte';
  import { accountStore } from '$lib/stores/accounts.svelte';
  import type { Folder } from '$lib/utils/tauri';

  let { accountId, folders }: { accountId: string; folders: Folder[] } = $props();

  // ── Reactive lists driven by folderStore prefs ────────────────────────────
  const favorites    = $derived(folderStore.getFavorites(accountId));
  const more         = $derived(folderStore.getMore(accountId));
  const moreExpanded = $derived(folderStore.isMoreExpanded(accountId));

  // ── Folder navigation ─────────────────────────────────────────────────────
  function selectFolder(folderName: string) {
    if (accountStore.activeAccountId !== accountId) {
      accountStore.activeAccountId = accountId;
    }
    folderStore.setActive(folderName);
    messageStore.clear();
    messageStore.load(accountId, folderName);
  }

  // ── Drag-and-drop state ───────────────────────────────────────────────────
  type Section = 'favorites' | 'more';

  let dragSrc       = $state<{ name: string; section: Section } | null>(null);
  /** The item we are hovering over and whether to insert before/after it. */
  let dropTarget    = $state<{ name: string; section: Section; pos: 'before' | 'after' } | null>(null);
  /** Which section header is highlighted as a drop zone. */
  let dropSection   = $state<Section | null>(null);

  // ── DnD handlers ──────────────────────────────────────────────────────────

  function startDrag(e: DragEvent, name: string, section: Section) {
    dragSrc = { name, section };
    e.dataTransfer!.effectAllowed = 'move';
    e.dataTransfer!.setData('text/plain', name);
  }

  function dragOver(e: DragEvent, name: string, section: Section) {
    e.preventDefault();
    e.dataTransfer!.dropEffect = 'move';
    dropSection = null;
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    const pos: 'before' | 'after' = e.clientY < rect.top + rect.height / 2 ? 'before' : 'after';
    dropTarget = { name, section, pos };
  }

  function drop(e: DragEvent, targetName: string, targetSection: Section) {
    e.preventDefault();
    if (!dragSrc) return;

    // Compute insert-before name from the drop position
    let insertBefore: string | null;
    if (dropTarget?.pos === 'before') {
      insertBefore = targetName;
    } else {
      // Insert after target = before the item that follows target
      const list = targetSection === 'favorites' ? favorites : more;
      const idx  = list.findIndex(f => f.name === targetName);
      insertBefore = idx + 1 < list.length ? list[idx + 1].name : null;
    }

    const { name: fromName, section: fromSection } = dragSrc;

    if (fromSection === targetSection) {
      // Reorder within same section
      if (fromSection === 'favorites') {
        folderStore.reorderFavorites(accountId, fromName, insertBefore);
      } else {
        folderStore.reorderMore(accountId, fromName, insertBefore);
      }
    } else if (fromSection === 'more' && targetSection === 'favorites') {
      // Move into favorites at drop position
      folderStore.toggleFavorite(accountId, fromName);       // adds to end of favorites
      folderStore.reorderFavorites(accountId, fromName, insertBefore);
    } else if (fromSection === 'favorites' && targetSection === 'more') {
      // Move out of favorites, into more at drop position
      folderStore.toggleFavorite(accountId, fromName);       // removes from favorites
      folderStore.reorderMore(accountId, fromName, insertBefore);
    }

    dragSrc = dropTarget = dropSection = null;
  }

  function dragEnd() {
    dragSrc = dropTarget = dropSection = null;
  }

  /** Drop on a section header: append to that section. */
  function dropOnSection(e: DragEvent, section: Section) {
    e.preventDefault();
    if (!dragSrc || dragSrc.section === section) { dropSection = null; return; }
    // Move to the other section, appended at the end
    folderStore.toggleFavorite(accountId, dragSrc.name);
    dragSrc = dropTarget = dropSection = null;
  }

  function dragOverSection(e: DragEvent, section: Section) {
    e.preventDefault();
    e.dataTransfer!.dropEffect = 'move';
    dropTarget  = null;
    dropSection = section;
  }

  /** Clear drop state when truly leaving the tree. */
  function treeLeave(e: DragEvent) {
    const related = e.relatedTarget as Node | null;
    if (!related || !(e.currentTarget as HTMLElement).contains(related)) {
      dropTarget = dropSection = null;
    }
  }

  // ── Drop-indicator helpers ────────────────────────────────────────────────
  function isDropBefore(name: string, section: Section): boolean {
    return dropTarget?.name === name && dropTarget.section === section && dropTarget.pos === 'before';
  }
  function isDropAfterLast(list: Folder[], section: Section): boolean {
    if (list.length === 0) return false;
    const last = list[list.length - 1];
    return dropTarget?.name === last.name && dropTarget.section === section && dropTarget.pos === 'after';
  }
</script>

<div class="folder-tree" role="list" ondragleave={treeLeave}>

  <!-- ── Favorites ──────────────────────────────────────────────────────── -->
  <div
    class="section-hdr"
    class:section-drop={dropSection === 'favorites'}
    role="group"
    ondragover={(e) => dragOverSection(e, 'favorites')}
    ondrop={(e) => dropOnSection(e, 'favorites')}
  >
    <svg width="9" height="9" viewBox="0 0 24 24" fill="currentColor" stroke="none" style="opacity:0.5;flex-shrink:0">
      <polygon points="12 2 15.09 8.26 22 9.27 17 14.14 18.18 21.02 12 17.77 5.82 21.02 7 14.14 2 9.27 8.91 8.26 12 2"/>
    </svg>
    Favorites
  </div>

  {#if favorites.length === 0}
    <p class="section-empty">Star a folder to pin it here</p>
  {:else}
    {#each favorites as folder (folder.name)}
      {#if isDropBefore(folder.name, 'favorites')}
        <div class="drop-line"></div>
      {/if}
      <FolderItem
        {folder}
        active={folderStore.activeFolder === folder.name}
        isFavorite={true}
        isDragging={dragSrc?.name === folder.name}
        onclick={() => selectFolder(folder.name)}
        onToggleFavorite={() => folderStore.toggleFavorite(accountId, folder.name)}
        ondragstart={(e) => startDrag(e, folder.name, 'favorites')}
        ondragover={(e) => dragOver(e, folder.name, 'favorites')}
        ondrop={(e) => drop(e, folder.name, 'favorites')}
        ondragend={dragEnd}
      />
    {/each}
    {#if isDropAfterLast(favorites, 'favorites')}
      <div class="drop-line"></div>
    {/if}
  {/if}

  <!-- ── More ───────────────────────────────────────────────────────────── -->
  {#if more.length > 0}
    <button
      class="more-toggle"
      class:section-drop={dropSection === 'more'}
      onclick={() => folderStore.toggleMoreExpanded(accountId)}
      ondragover={(e) => dragOverSection(e, 'more')}
      ondrop={(e) => dropOnSection(e, 'more')}
    >
      <svg
        width="9" height="9" viewBox="0 0 24 24" fill="none"
        stroke="currentColor" stroke-width="2.5"
        style:transform={moreExpanded ? 'rotate(0deg)' : 'rotate(-90deg)'}
        style="transition:transform 150ms;flex-shrink:0"
      >
        <path d="M6 9l6 6 6-6"/>
      </svg>
      More
      <span class="more-count">{more.length}</span>
    </button>

    {#if moreExpanded}
      {#each more as folder (folder.name)}
        {#if isDropBefore(folder.name, 'more')}
          <div class="drop-line"></div>
        {/if}
        <FolderItem
          {folder}
          active={folderStore.activeFolder === folder.name}
          isFavorite={false}
          isDragging={dragSrc?.name === folder.name}
          onclick={() => selectFolder(folder.name)}
          onToggleFavorite={() => folderStore.toggleFavorite(accountId, folder.name)}
          ondragstart={(e) => startDrag(e, folder.name, 'more')}
          ondragover={(e) => dragOver(e, folder.name, 'more')}
          ondrop={(e) => drop(e, folder.name, 'more')}
          ondragend={dragEnd}
        />
      {/each}
      {#if isDropAfterLast(more, 'more')}
        <div class="drop-line"></div>
      {/if}
    {/if}
  {/if}

</div>

<style>
  .folder-tree {
    padding: 2px 0 6px;
  }

  /* ── Section headers ── */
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

  /* ── More toggle ── */
  .more-toggle {
    display: flex;
    align-items: center;
    gap: 5px;
    width: 100%;
    padding: 5px 10px 4px 14px;
    border: none;
    background: transparent;
    color: var(--text-tertiary);
    font-size: var(--text-xs);
    font-family: var(--font-sans);
    cursor: pointer;
    text-align: left;
    border-radius: 4px;
    margin: 2px 0 0;
    transition: color 80ms, background 80ms;
  }
  .more-toggle:hover {
    color: var(--text-secondary);
    background: var(--bg-overlay);
  }
  .more-toggle.section-drop {
    background: var(--accent-dim);
    color: var(--accent);
  }

  .more-count {
    margin-left: auto;
    font-size: 10px;
    opacity: 0.6;
    padding-right: 4px;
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
