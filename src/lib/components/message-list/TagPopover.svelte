<script lang="ts" module>
  /** A message to tag, and the account whose tag list it uses. */
  export interface TagTarget {
    id:        number;
    accountId: string;
  }
</script>

<script lang="ts">
  import { untrack } from 'svelte';
  import { messageFlagsStore, TAG_COLOR_PRESETS, type TagDef } from '$lib/stores/messageFlags.svelte';

  let {
    targets,
    anchorEl,
    at,
    onclose,
  }: {
    /** The messages (several from a multi-selection, maybe of different accounts). */
    targets:    TagTarget[];
    /** Opens under this button (which toggles it)… */
    anchorEl?:  HTMLElement;
    /** …or at this point (a right-click menu's Tag…). */
    at?:        { x: number; y: number };
    onclose:    () => void;
  } = $props();

  let query         = $state('');
  let selectedColor = $state(TAG_COLOR_PRESETS[0]);
  let inputEl       = $state<HTMLInputElement | null>(null);

  // Below the anchor button, right edges lined up, or at the point (fixed,
  // so it escapes scroll clipping); kept inside the window.
  let popoverEl = $state<HTMLDivElement | null>(null);
  // svelte-ignore state_referenced_locally (placed once, where it opened)
  const rect  = anchorEl?.getBoundingClientRect();
  // svelte-ignore state_referenced_locally
  let top     = $state(rect ? rect.bottom + 4 : (at?.y ?? 0));
  // svelte-ignore state_referenced_locally
  const left  = at && !rect ? Math.max(8, Math.min(at.x, window.innerWidth - 228)) : null;
  const right = rect ? window.innerWidth - rect.right : null;

  /** Above the point / button when it would run off the bottom. */
  function fit() {
    const h = popoverEl?.offsetHeight ?? 0;
    if (top + h <= window.innerHeight - 8) return;
    const above = (rect ? rect.top - 4 : (at?.y ?? 0)) - h;
    top = Math.max(8, above);
  }

  // svelte-ignore state_referenced_locally (the messages it opened for)
  const accounts = [...new Set(targets.map(t => t.accountId))];

  /** The accounts' tags (one entry per name; the first account's colour). */
  const tagDefs = $derived.by(() => {
    const seen = new Map<string, TagDef>();
    for (const a of accounts) {
      for (const d of messageFlagsStore.getTagDefs(a)) if (!seen.has(d.name)) seen.set(d.name, d);
    }
    return [...seen.values()];
  });
  // (As they were at open, like appliedAtOpen below.)
  const recentTags = untrack(() => accounts.flatMap(a => messageFlagsStore.getRecentTags(a)));

  /** How many of the messages have the tag. */
  function countWith(name: string): number {
    return targets.filter(t => messageFlagsStore.getFlags(t.id).tags.includes(name)).length;
  }

  /**
   * Tags the messages had when the list opened: they're listed first, so one
   * is easy to take off.  Fixed while it's open, so a tag doesn't jump away
   * from under the pointer when it's clicked.
   */
  const appliedAtOpen = untrack(() => [...new Set(targets.flatMap(t => messageFlagsStore.getFlags(t.id).tags))]);

  // Filtered list: the message's tags, then recents, then the rest, all searched by query
  const filteredDefs = $derived.by(() => {
    const first = new Set(appliedAtOpen);
    const recentSet = new Set(recentTags);
    const sorted = [
      ...appliedAtOpen.flatMap(name => tagDefs.filter(d => d.name === name)),
      ...tagDefs.filter(d => !first.has(d.name) && recentSet.has(d.name)),
      ...tagDefs.filter(d => !first.has(d.name) && !recentSet.has(d.name)),
    ];
    const q = query.toLowerCase().trim();
    return q ? sorted.filter(d => d.name.toLowerCase().includes(q)) : sorted;
  });

  /** Where the tags it had end in the list (a divider goes after them). */
  const appliedCount = $derived(filteredDefs.filter(d => appliedAtOpen.includes(d.name)).length);

  const showCreate = $derived(
    query.trim().length > 0 &&
    !tagDefs.some(d => d.name.toLowerCase() === query.trim().toLowerCase())
  );

  /** Off all of them when they all have it, else on the rest. */
  function toggleTag(name: string) {
    if (countWith(name) === targets.length) {
      for (const t of targets) messageFlagsStore.removeTag(t.id, name);
      return;
    }
    const color = tagDefs.find(d => d.name === name)?.color ?? TAG_COLOR_PRESETS[0];
    for (const t of targets) {
      // (Adds the tag to an account's list that doesn't have it yet.)
      if (!messageFlagsStore.getFlags(t.id).tags.includes(name)) messageFlagsStore.createAndAddTag(t.accountId, t.id, name, color);
    }
  }

  function createTag() {
    const name = query.trim();
    if (!name) return;
    for (const t of targets) messageFlagsStore.createAndAddTag(t.accountId, t.id, name, selectedColor);
    query         = '';
    selectedColor = TAG_COLOR_PRESETS[0];
    inputEl?.focus();
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.key === 'Escape') { onclose(); return; }
    if (e.key === 'Enter') {
      e.preventDefault();
      // Only for a search: the first row may be a tag it has, to take off.
      if (!query.trim()) return;
      if (filteredDefs.length > 0 && !showCreate) {
        toggleTag(filteredDefs[0].name);
        query = '';
      } else if (showCreate) {
        createTag();
      }
    }
  }

  function onClickOutside(e: MouseEvent) {
    const target = e.target as Element;
    // The button that opened it toggles it (closing it here would let its
    // click open it again).
    if (anchorEl?.contains(target)) return;
    if (!target.closest('.tag-popover')) {
      onclose();
    }
  }

  $effect(() => {
    untrack(fit);
    requestAnimationFrame(() => inputEl?.focus());
    document.addEventListener('mousedown', onClickOutside, true);
    return () => document.removeEventListener('mousedown', onClickOutside, true);
  });
</script>

<!-- svelte-ignore a11y_no_static_element_interactions -->
<div
  bind:this={popoverEl}
  class="tag-popover"
  style:top="{top}px"
  style:right={right === null ? undefined : `${right}px`}
  style:left={left === null ? undefined : `${left}px`}
  onkeydown={onKeydown}
>
  <!-- Search input -->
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
  {#if filteredDefs.length > 0}
    <div class="tag-list">
      {#each filteredDefs as def, i (def.name)}
        {@const n = countWith(def.name)}
        {@const applied = n > 0 && n === targets.length}
        <button
          class="tag-option"
          class:applied
          class:partial={n > 0 && !applied}
          title={n > 0 && !applied ? `On ${n} of ${targets.length}: click to add it to all` : undefined}
          class:last-applied={i === appliedCount - 1 && i < filteredDefs.length - 1}
          onclick={() => toggleTag(def.name)}
          type="button"
        >
          <span class="tag-color-dot" style="background:{def.color}; box-shadow: 0 0 0 1px {def.color}44"></span>
          <span class="tag-label">{def.name}</span>
          {#if applied}
            <svg class="tag-check" width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round">
              <polyline points="20 6 9 17 4 12"/>
            </svg>
          {:else if n > 0}
            <svg class="tag-check" width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round">
              <line x1="6" y1="12" x2="18" y2="12"/>
            </svg>
          {/if}
        </button>
      {/each}
    </div>
  {:else if !showCreate}
    <p class="tag-empty">No tags yet — type a name to create one</p>
  {/if}

  <!-- Create new tag -->
  {#if showCreate}
    <div class="tag-create-section">
      <!-- Color picker row -->
      <div class="color-picker-row">
        <span class="color-picker-label">Color</span>
        <div class="color-swatches">
          {#each TAG_COLOR_PRESETS as color (color)}
            <button
              class="color-swatch"
              class:selected={selectedColor === color}
              style="background: {color}"
              onclick={(e) => { e.stopPropagation(); selectedColor = color; }}
              type="button"
              title={color}
            >
              {#if selectedColor === color}
                <svg width="8" height="8" viewBox="0 0 24 24" fill="none" stroke="white" stroke-width="3" stroke-linecap="round" stroke-linejoin="round">
                  <polyline points="20 6 9 17 4 12"/>
                </svg>
              {/if}
            </button>
          {/each}
        </div>
      </div>

      <!-- Create button -->
      <button class="tag-create-btn" onclick={createTag} type="button">
        <span class="tag-color-dot" style="background:{selectedColor}; box-shadow: 0 0 0 1px {selectedColor}44"></span>
        <svg width="9" height="9" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round">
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
    width: 220px;
    background: var(--bg-overlay);
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    box-shadow: var(--shadow-md);
    overflow: hidden;
    display: flex;
    flex-direction: column;
  }

  /* ── Search ── */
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

  /* ── Tag list ── */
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

  /* The message's tags are listed first; a line under them. */
  .tag-option.last-applied {
    margin-bottom: 4px;
    box-shadow: 0 4px 0 -3px var(--border-subtle);
  }

  .tag-option.applied,
  .tag-option.partial {
    color: var(--text-primary);
  }

  .tag-color-dot {
    width: 8px;
    height: 8px;
    border-radius: 50%;
    flex-shrink: 0;
    display: inline-block;
  }

  .tag-label {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .tag-check {
    color: var(--text-tertiary);
    flex-shrink: 0;
  }

  .tag-empty {
    padding: 10px 12px;
    font-size: var(--text-xs);
    color: var(--text-tertiary);
    margin: 0;
  }

  /* ── Create section ── */
  .tag-create-section {
    border-top: 1px solid var(--border-subtle);
    padding: 6px 0 3px;
  }

  .color-picker-row {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 2px 10px 6px;
  }

  .color-picker-label {
    font-size: var(--text-xs);
    color: var(--text-tertiary);
    flex-shrink: 0;
  }

  .color-swatches {
    display: flex;
    gap: 5px;
    flex-wrap: wrap;
  }

  .color-swatch {
    width: 14px;
    height: 14px;
    border-radius: 50%;
    border: none;
    cursor: pointer;
    padding: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    transition: transform 80ms, box-shadow 80ms;
    flex-shrink: 0;
  }

  .color-swatch:hover {
    transform: scale(1.2);
  }

  .color-swatch.selected {
    box-shadow: 0 0 0 2px var(--bg-overlay), 0 0 0 3px currentColor;
    outline: none;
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
    color: var(--text-tertiary);
    flex-shrink: 0;
  }

  .tag-create-name {
    color: var(--accent);
    font-weight: var(--weight-medium);
  }
</style>
