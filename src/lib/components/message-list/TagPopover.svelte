<script lang="ts">
  import { messageFlagsStore } from '$lib/stores/messageFlags.svelte';

  let {
    accountId,
    folderName,
    uid,
    anchorEl,
    onclose,
  }: {
    accountId:  string;
    folderName: string;
    uid:        number;
    anchorEl:   HTMLElement;
    onclose:    () => void;
  } = $props();

  let query   = $state('');
  let inputEl = $state<HTMLInputElement | null>(null);

  // Position the popover below the anchor button
  const rect = anchorEl.getBoundingClientRect();
  const top  = rect.bottom + 4;
  // Align right edge of popover with right edge of anchor
  const right = window.innerWidth - rect.right;

  const appliedTags = $derived(messageFlagsStore.getFlags(accountId, folderName, uid).tags);
  const recentTags  = $derived(messageFlagsStore.getRecentTags(accountId));
  const allTags     = $derived(messageFlagsStore.getAllTags(accountId));

  // Filtered list: union of recent + all, searched by query
  const filteredTags = $derived.by(() => {
    const pool = [...new Set([...recentTags, ...allTags])];
    if (!query.trim()) return pool;
    return pool.filter(t => t.toLowerCase().includes(query.toLowerCase().trim()));
  });

  const showCreate = $derived(
    query.trim().length > 0 &&
    !allTags.some(t => t.toLowerCase() === query.trim().toLowerCase())
  );

  function toggleTag(tag: string) {
    messageFlagsStore.toggleTag(accountId, folderName, uid, tag);
  }

  function createTag() {
    const name = query.trim();
    if (!name) return;
    messageFlagsStore.createAndAddTag(accountId, folderName, uid, name);
    query = '';
    inputEl?.focus();
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.key === 'Escape') { onclose(); return; }
    if (e.key === 'Enter') {
      e.preventDefault();
      if (filteredTags.length > 0) {
        toggleTag(filteredTags[0]);
        query = '';
      } else if (showCreate) {
        createTag();
      }
    }
  }

  function onClickOutside(e: MouseEvent) {
    if (!(e.target as Element).closest('.tag-popover')) {
      onclose();
    }
  }

  $effect(() => {
    // Autofocus input and register click-outside handler
    requestAnimationFrame(() => inputEl?.focus());
    document.addEventListener('mousedown', onClickOutside, true);
    return () => document.removeEventListener('mousedown', onClickOutside, true);
  });
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  class="tag-popover"
  style="top:{top}px; right:{right}px"
  onkeydown={onKeydown}
>
  <!-- Search / create input -->
  <div class="tag-search-row">
    <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round" style="flex-shrink:0;color:var(--text-tertiary)">
      <circle cx="11" cy="11" r="8"/><path d="m21 21-4.35-4.35"/>
    </svg>
    <input
      bind:this={inputEl}
      bind:value={query}
      class="tag-search-input"
      placeholder="Search or create tag…"
      type="text"
    />
  </div>

  <!-- Tag list -->
  {#if filteredTags.length > 0}
    <div class="tag-list">
      {#each filteredTags as tag (tag)}
        {@const applied = appliedTags.includes(tag)}
        <button
          class="tag-option"
          class:applied
          onclick={() => toggleTag(tag)}
          type="button"
        >
          <span class="tag-dot" class:visible={applied}></span>
          <span class="tag-label">{tag}</span>
          {#if applied}
            <svg class="tag-check" width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round">
              <polyline points="20 6 9 17 4 12"/>
            </svg>
          {/if}
        </button>
      {/each}
    </div>
  {:else if !showCreate}
    <p class="tag-empty">No tags yet</p>
  {/if}

  <!-- Create new tag -->
  {#if showCreate}
    <div class="tag-create-row">
      <button class="tag-create-btn" onclick={createTag} type="button">
        <svg width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round">
          <line x1="12" y1="5" x2="12" y2="19"/><line x1="5" y1="12" x2="19" y2="12"/>
        </svg>
        Create <span class="tag-create-name">"{query.trim()}"</span>
      </button>
    </div>
  {/if}
</div>

<style>
  .tag-popover {
    position: fixed;
    z-index: 500;
    width: 210px;
    background: var(--bg-overlay);
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    box-shadow: var(--shadow-md);
    overflow: hidden;
    display: flex;
    flex-direction: column;
  }

  .tag-search-row {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 7px 10px;
    border-bottom: 1px solid var(--border-subtle);
  }

  .tag-search-input {
    flex: 1;
    background: none;
    border: none;
    outline: none;
    font-size: var(--text-sm);
    color: var(--text-primary);
    caret-color: var(--accent);
    font-family: var(--font-sans);
  }

  .tag-search-input::placeholder {
    color: var(--text-tertiary);
  }

  .tag-list {
    overflow-y: auto;
    max-height: 180px;
    padding: 3px 0;
  }

  .tag-option {
    display: flex;
    align-items: center;
    gap: 7px;
    width: 100%;
    padding: 5px 10px;
    background: none;
    border: none;
    cursor: pointer;
    font-size: var(--text-sm);
    color: var(--text-secondary);
    font-family: var(--font-sans);
    text-align: left;
    transition: background 80ms, color 80ms;
  }

  .tag-option:hover {
    background: var(--bg-surface);
    color: var(--text-primary);
  }

  .tag-option.applied {
    color: var(--text-primary);
  }

  .tag-dot {
    width: 6px;
    height: 6px;
    border-radius: 50%;
    border: 1px solid var(--border-muted);
    flex-shrink: 0;
    transition: background 80ms, border-color 80ms;
  }

  .tag-dot.visible {
    background: var(--accent);
    border-color: var(--accent-border);
  }

  .tag-label {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .tag-check {
    color: var(--accent);
    flex-shrink: 0;
  }

  .tag-empty {
    padding: 10px 12px;
    font-size: var(--text-xs);
    color: var(--text-tertiary);
    margin: 0;
  }

  .tag-create-row {
    border-top: 1px solid var(--border-subtle);
    padding: 3px 0;
  }

  .tag-create-btn {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    padding: 5px 10px;
    background: none;
    border: none;
    cursor: pointer;
    font-size: var(--text-sm);
    color: var(--text-secondary);
    font-family: var(--font-sans);
    text-align: left;
    transition: background 80ms, color 80ms;
  }

  .tag-create-btn:hover {
    background: var(--bg-surface);
    color: var(--text-primary);
  }

  .tag-create-btn svg {
    color: var(--accent);
    flex-shrink: 0;
  }

  .tag-create-name {
    color: var(--accent);
    font-weight: var(--weight-medium);
  }
</style>
