<script lang="ts">
  // Emoji panel for the editor: search, groups (tabs scroll to them),
  // recently used.  Clicking an emoji puts it in and keeps the panel open;
  // Enter in the search puts in the first match and closes it.
  import { settingsStore } from '$lib/stores/settings.svelte';
  import { onMount, onDestroy, tick } from 'svelte';
  import Icon from '$lib/components/ui/Icon.svelte';
  import { loadEmoji, recentEmoji, rememberEmoji, searchEmoji, type Emoji, type EmojiGroup } from '$lib/emoji';

  let {
    anchorEl,
    onpick,
    onclose,
  }: {
    anchorEl: HTMLElement;
    onpick:   (char: string) => void;
    onclose:  () => void;
  } = $props();

  // Wider with larger text (Appearance → Text size).
  const WIDTH = $derived(Math.round(344 * settingsStore.general.textScale));

  let groups  = $state<EmojiGroup[]>([]);
  let failed  = $state(false);
  let query   = $state('');
  let recent  = $state<string[]>(recentEmoji());
  /** Shown in the footer (hovered or focused). */
  let current = $state<Emoji | null>(null);
  let activeGroup = $state('recent');

  const names = $derived(new Map(groups.flatMap(g => g.emojis.map(e => [e.char, e.name] as const))));
  const results = $derived(query.trim() ? searchEmoji(groups, query) : []);
  const recentEmojis = $derived(recent.map(char => ({ char, name: names.get(char) ?? '' })));
  const tabs = $derived([
    ...(recent.length ? [{ id: 'recent', name: 'Recently used', icon: '' }] : []),
    ...groups.map(g => ({ id: g.id, name: g.name, icon: g.icon })),
  ]);

  let panelEl  = $state<HTMLDivElement | null>(null);
  let scrollEl = $state<HTMLDivElement | null>(null);
  let searchEl = $state<HTMLInputElement | null>(null);
  let pos      = $state({ top: 0, left: 0 });

  function pick(e: Emoji, close = false) {
    onpick(e.char);
    rememberEmoji(e.char);
    recent = recentEmoji();
    if (close) onclose();
  }

  function onSearchKeydown(e: KeyboardEvent) {
    if (e.key === 'Enter') {
      e.preventDefault();
      if (results[0]) pick(results[0], true);
    }
  }

  async function showGroup(id: string) {
    query = '';
    await tick();
    const section = scrollEl?.querySelector<HTMLElement>(`[data-group="${id}"]`);
    // The scroll box is the sections' offset parent.
    if (scrollEl && section) scrollEl.scrollTop = section.offsetTop;
    activeGroup = id;
  }

  /** The tab of the group at the top of the scrolled list. */
  function onScroll() {
    if (!scrollEl || query) return;
    const top = scrollEl.scrollTop + 4;
    let found = tabs[0]?.id ?? 'recent';
    for (const section of scrollEl.querySelectorAll<HTMLElement>('[data-group]')) {
      if (section.offsetTop <= top) found = section.dataset.group ?? found;
    }
    activeGroup = found;
  }

  // ── Popover position (below the button, or above when there's no room) ──

  function reposition() {
    const rect = anchorEl.getBoundingClientRect();
    const left = Math.max(8, Math.min(rect.left, window.innerWidth - WIDTH - 8));
    let top = rect.bottom + 4;
    const height = panelEl?.offsetHeight ?? 0;
    if (top + height > window.innerHeight - 8) top = Math.max(8, rect.top - height - 4);
    pos = { top, left };
  }

  function onDocMousedown(e: MouseEvent) {
    if (panelEl && !panelEl.contains(e.target as Node) && !anchorEl.contains(e.target as Node)) onclose();
  }

  function onDocKeydown(e: KeyboardEvent) {
    if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      onclose();
    }
  }

  onMount(() => {
    reposition();
    requestAnimationFrame(reposition);
    searchEl?.focus();
    document.addEventListener('mousedown', onDocMousedown);
    document.addEventListener('keydown', onDocKeydown, true);
    if (!recent.length) activeGroup = 'smileys_emotion';
    loadEmoji()
      .then(g => { groups = g; })
      .catch(e => {
        console.error('Emoji failed to load:', e);
        failed = true;
      });
  });

  onDestroy(() => {
    document.removeEventListener('mousedown', onDocMousedown);
    document.removeEventListener('keydown', onDocKeydown, true);
  });
</script>

{#snippet grid(emojis: Emoji[])}
  <div class="ep-grid">
    {#each emojis as e (e.char)}
      <button
        type="button"
        class="ep-emoji"
        title={e.name}
        aria-label={e.name || e.char}
        onmousedown={(ev) => ev.preventDefault()}
        onclick={() => pick(e)}
        onmouseenter={() => (current = e)}
        onfocus={() => (current = e)}
      >{e.char}</button>
    {/each}
  </div>
{/snippet}

<div
  class="emoji-picker"
  bind:this={panelEl}
  style:top="{pos.top}px"
  style:left="{pos.left}px"
  style:width="{WIDTH}px"
  role="dialog"
  aria-label="Emoji"
>
  <label class="ep-search">
    <Icon name="search" size={13} />
    <input
      bind:this={searchEl}
      bind:value={query}
      type="search"
      placeholder="Search emoji"
      spellcheck="false"
      autocomplete="off"
      onkeydown={onSearchKeydown}
    />
  </label>

  {#if !query}
    <div class="ep-tabs" role="tablist" aria-label="Emoji groups">
      {#each tabs as t (t.id)}
        <button
          type="button"
          class="ep-tab"
          class:active={activeGroup === t.id}
          role="tab"
          aria-selected={activeGroup === t.id}
          title={t.name}
          onmousedown={(ev) => ev.preventDefault()}
          onclick={() => showGroup(t.id)}
        >
          {#if t.id === 'recent'}<Icon name="clock" size={14} />{:else}{t.icon}{/if}
        </button>
      {/each}
    </div>
  {/if}

  <div class="ep-scroll" bind:this={scrollEl} onscroll={onScroll}>
    {#if failed}
      <p class="ep-empty">Emoji couldn't be loaded.</p>
    {:else if query}
      {#if results.length}
        {@render grid(results)}
      {:else if groups.length}
        <p class="ep-empty">No emoji found for "{query.trim()}"</p>
      {/if}
    {:else}
      {#if recentEmojis.length}
        <section data-group="recent">
          <h4 class="ep-heading">Recently used</h4>
          {@render grid(recentEmojis)}
        </section>
      {/if}
      {#each groups as g (g.id)}
        <section class="ep-group" data-group={g.id}>
          <h4 class="ep-heading">{g.name}</h4>
          {@render grid(g.emojis)}
        </section>
      {/each}
    {/if}
  </div>

  <div class="ep-footer">
    {#if current}
      <span class="ep-footer-emoji">{current.char}</span>
      <span class="ep-footer-name">{current.name}</span>
    {:else}
      <span class="ep-footer-name hint">Click to add · Enter adds the first match</span>
    {/if}
  </div>
</div>

<style>
  .emoji-picker {
    position: fixed;
    z-index: 600;
    display: flex;
    flex-direction: column;
    height: 380px;
    max-height: calc(100vh - 16px);
    border: 1px solid var(--border-muted);
    border-radius: 8px;
    background: var(--bg-overlay);
    box-shadow: var(--shadow-md), 0 10px 28px rgba(0, 0, 0, 0.35);
    overflow: hidden;
    user-select: none;
  }

  .ep-search {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 8px 8px 4px;
    padding: 0 8px;
    height: 28px;
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    background: var(--bg-surface);
    color: var(--text-tertiary);
  }

  .ep-search:focus-within { border-color: var(--accent); }

  .ep-search input {
    flex: 1;
    min-width: 0;
    border: none;
    outline: none;
    background: none;
    color: var(--text-primary);
    font: inherit;
    font-size: var(--text-sm);
    user-select: text;
  }

  .ep-search input::-webkit-search-cancel-button { display: none; }

  .ep-tabs {
    display: flex;
    gap: 1px;
    padding: 0 6px 4px;
    border-bottom: 1px solid var(--border-subtle);
  }

  .ep-tab {
    flex: 1;
    display: flex;
    align-items: center;
    justify-content: center;
    height: 28px;
    padding: 0;
    border: none;
    border-bottom: 2px solid transparent;
    border-radius: 4px 4px 0 0;
    background: none;
    color: var(--text-secondary);
    font-family: var(--font-emoji);
    font-size: calc(16px * var(--text-scale));
    cursor: pointer;
    filter: grayscale(0.6);
    opacity: 0.75;
  }

  .ep-tab:hover { background: var(--bg-inset, var(--bg-surface)); opacity: 1; filter: none; }
  .ep-tab.active { border-bottom-color: var(--accent); opacity: 1; filter: none; color: var(--accent); }

  .ep-scroll {
    position: relative;
    flex: 1;
    min-height: 0;
    overflow-y: auto;
    padding: 0 6px 6px;
  }

  /* Off-screen groups aren't laid out until scrolled to. */
  .ep-group {
    content-visibility: auto;
    contain-intrinsic-size: auto 400px;
  }

  .ep-heading {
    position: sticky;
    top: 0;
    z-index: 1;
    margin: 0;
    padding: 7px 4px 4px;
    background: var(--bg-overlay);
    color: var(--text-tertiary);
    font-size: calc(11px * var(--text-scale));
    font-weight: var(--weight-semibold);
  }

  .ep-grid {
    display: grid;
    grid-template-columns: repeat(9, 1fr);
  }

  .ep-emoji {
    display: flex;
    align-items: center;
    justify-content: center;
    aspect-ratio: 1;
    padding: 0;
    border: none;
    border-radius: 6px;
    background: none;
    font-family: var(--font-emoji);
    font-size: calc(22px * var(--text-scale));
    line-height: 1;
    cursor: pointer;
  }

  .ep-emoji:hover,
  .ep-emoji:focus-visible {
    background: var(--accent-dim);
    outline: none;
  }

  .ep-empty {
    margin: 24px 8px;
    color: var(--text-tertiary);
    font-size: var(--text-sm);
    text-align: center;
  }

  .ep-footer {
    display: flex;
    align-items: center;
    gap: 8px;
    height: 34px;
    padding: 0 10px;
    border-top: 1px solid var(--border-subtle);
    color: var(--text-secondary);
    font-size: var(--text-xs);
  }

  .ep-footer-emoji {
    font-family: var(--font-emoji);
    font-size: calc(20px * var(--text-scale));
  }

  .ep-footer-name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .ep-footer-name::first-letter { text-transform: uppercase; }
  .ep-footer-name.hint { color: var(--text-tertiary); }
</style>
