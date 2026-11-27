<script lang="ts">
  import type { Folder } from '$lib/api';

  let {
    folder,
    active       = false,
    isFavorite   = false,
    isDragging   = false,
    onclick,
    onToggleFavorite,
    ondragstart,
    ondragover,
    ondrop,
    ondragend,
  }: {
    folder:            Folder;
    active?:           boolean;
    isFavorite?:       boolean;
    isDragging?:       boolean;
    onclick?:          () => void;
    onToggleFavorite?: () => void;
    ondragstart?:      (e: DragEvent) => void;
    ondragover?:       (e: DragEvent) => void;
    ondrop?:           (e: DragEvent) => void;
    ondragend?:        (e: DragEvent) => void;
  } = $props();

  const SPECIAL_ICONS: Record<string, string> = {
    Inbox:   '📥',
    Sent:    '📤',
    Drafts:  '✏️',
    Trash:   '🗑️',
    Junk:    '🚫',
    Archive: '📦',
    Starred: '⭐',
  };

  const label = $derived(folder.name.split(folder.delimiter ?? '/').pop() ?? folder.name);
  /** Unread badge (not for Sent / Drafts, where "unread" means nothing). */
  const unread = $derived(
    folder.special_use === 'Sent' || folder.special_use === 'Drafts' ? 0 : (folder.unread_count ?? 0)
  );
  const icon  = $derived(SPECIAL_ICONS[folder.special_use ?? ''] ?? SPECIAL_ICONS[label] ?? '📁');
</script>

<!-- Outer row: draggable host -->
<div
  class="f-row"
  class:f-dragging={isDragging}
  draggable="true"
  role="row"
  tabindex="-1"
  {ondragstart}
  {ondragover}
  {ondrop}
  {ondragend}
>
  <!-- Drag handle (⠿) — visible on row hover -->
  <span class="f-drag-handle" aria-hidden="true">
    <svg width="8" height="13" viewBox="0 0 8 14" fill="currentColor">
      <circle cx="2" cy="2"  r="1.1"/>
      <circle cx="6" cy="2"  r="1.1"/>
      <circle cx="2" cy="7"  r="1.1"/>
      <circle cx="6" cy="7"  r="1.1"/>
      <circle cx="2" cy="12" r="1.1"/>
      <circle cx="6" cy="12" r="1.1"/>
    </svg>
  </span>

  <!-- Main click target (folder icon + name) -->
  <button
    class="f-btn"
    class:f-active={active}
    type="button"
    {onclick}
  >
    <span class="f-icon">{icon}</span>
    <span class="f-label" class:f-unread={unread > 0}>{label}</span>
    {#if unread > 0}
      <span class="folder-count" title="{unread} unread">{unread > 999 ? '999+' : unread}</span>
    {/if}
  </button>

  <!-- Star button — always rendered, shown/highlighted on hover or when starred -->
  <button
    class="f-star"
    class:f-starred={isFavorite}
    type="button"
    onclick={(e) => { e.stopPropagation(); onToggleFavorite?.(); }}
    title={isFavorite ? 'Remove from Favorites' : 'Add to Favorites'}
    aria-label={isFavorite ? 'Remove from Favorites' : 'Add to Favorites'}
  >
    {#if isFavorite}
      <svg width="11" height="11" viewBox="0 0 24 24" fill="currentColor" stroke="none">
        <polygon points="12 2 15.09 8.26 22 9.27 17 14.14 18.18 21.02 12 17.77 5.82 21.02 7 14.14 2 9.27 8.91 8.26 12 2"/>
      </svg>
    {:else}
      <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2">
        <polygon points="12 2 15.09 8.26 22 9.27 17 14.14 18.18 21.02 12 17.77 5.82 21.02 7 14.14 2 9.27 8.91 8.26 12 2"/>
      </svg>
    {/if}
  </button>
</div>

<style>
  .f-row {
    display: flex;
    align-items: center;
    gap: 0;
    position: relative;
    transition: opacity 80ms;
  }
  .f-row.f-dragging {
    opacity: 0.3;
  }

  /* ── Drag handle ── */
  .f-drag-handle {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 16px;
    height: 26px;
    flex-shrink: 0;
    margin-left: 4px;
    color: var(--text-tertiary);
    opacity: 0;
    cursor: grab;
    transition: opacity 80ms;
  }
  .f-row:hover .f-drag-handle { opacity: 0.45; }
  .f-drag-handle:active       { cursor: grabbing; }

  /* ── Main folder button ── */
  .f-btn {
    flex: 1;
    display: flex;
    align-items: center;
    gap: 7px;
    padding: 4px 6px 4px 4px;
    border: none;
    background: transparent;
    color: var(--text-secondary);
    font-size: var(--text-sm);
    font-family: var(--font-sans);
    cursor: pointer;
    text-align: left;
    border-radius: 4px;
    transition: background 80ms, color 80ms;
    min-width: 0;
    line-height: 1.3;
  }
  .f-row:hover .f-btn { background: var(--bg-overlay); color: var(--text-primary); }
  .f-btn.f-active     { background: var(--accent-dim); color: var(--accent); font-weight: var(--weight-medium); }

  .f-icon  { font-size: 12px; line-height: 1; flex-shrink: 0; }
  .f-label { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; flex: 1; }
  .f-label.f-unread { color: var(--text-primary); font-weight: var(--weight-semibold); }

  /* ── Star button ── */
  .f-star {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 22px;
    height: 22px;
    border: none;
    border-radius: 3px;
    background: transparent;
    color: var(--text-tertiary);
    cursor: pointer;
    flex-shrink: 0;
    opacity: 0;
    padding: 0;
    margin-right: 4px;
    transition: opacity 80ms, background 80ms, color 80ms;
  }
  .f-row:hover .f-star { opacity: 0.7; }
  .f-star.f-starred    { opacity: 1; color: var(--accent); }
  .f-star:hover        { opacity: 1 !important; background: var(--bg-overlay); color: var(--accent); }
</style>
