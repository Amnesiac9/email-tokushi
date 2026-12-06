<script lang="ts">
  // The calendar header's search box (Ctrl+F): events in every calendar,
  // listed in place of the grid while there are words in it.
  import Icon from '../ui/Icon.svelte';
  import { calendarStore } from '$lib/stores/calendar.svelte';
  import { uiStore } from '$lib/stores/ui.svelte';

  let input = $state<HTMLInputElement | null>(null);
  let timer: ReturnType<typeof setTimeout> | null = null;

  function onInput(text: string) {
    calendarStore.searchText = text;
    if (timer) clearTimeout(timer);
    timer = setTimeout(() => calendarStore.search(text), 250);
  }

  function searchNow() {
    if (timer) clearTimeout(timer);
    calendarStore.search(calendarStore.searchText);
  }

  function clear() {
    if (timer) clearTimeout(timer);
    calendarStore.clearSearch();
    input?.blur();
  }

  function onKeydown(e: KeyboardEvent) {
    if (e.key === 'Enter') {
      e.preventDefault();
      searchNow();
    } else if (e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      clear();
    }
  }

  // Ctrl+F: to the search box.
  function onWindowKeydown(e: KeyboardEvent) {
    if (uiStore.mode !== 'calendar' || uiStore.settingsOpen) return;
    if ((e.ctrlKey || e.metaKey) && !e.shiftKey && !e.altKey && e.key.toLowerCase() === 'f') {
      e.preventDefault();
      input?.focus();
      input?.select();
    }
  }
</script>

<svelte:window onkeydown={onWindowKeydown} />

<div class="search" class:filled={calendarStore.searchText !== ''}>
  <Icon name="search" size={13} />
  <input
    bind:this={input}
    type="search"
    placeholder="Search events"
    aria-label="Search events"
    spellcheck="false"
    value={calendarStore.searchText}
    oninput={(e) => onInput((e.target as HTMLInputElement).value)}
    onkeydown={onKeydown}
    onfocus={() => { if (calendarStore.searchText.trim()) calendarStore.searchShown = true; }}
  />
  {#if calendarStore.searchText}
    <button type="button" class="clear" title="Clear the search (Esc)" aria-label="Clear the search" onclick={clear}>
      <Icon name="close" size={10} strokeWidth={2.5} />
    </button>
  {/if}
</div>

<style>
  .search {
    display: flex;
    align-items: center;
    gap: 6px;
    flex: 0 1 240px;
    min-width: 120px;
    height: 28px;
    padding: 0 6px 0 9px;
    border: 1px solid var(--border-muted);
    border-radius: 6px;
    background: var(--bg-inset);
    color: var(--text-tertiary);
  }

  .search:focus-within {
    border-color: var(--accent-border);
    color: var(--text-secondary);
  }

  input {
    flex: 1;
    min-width: 0;
    border: none;
    outline: none;
    background: none;
    color: var(--text-primary);
    font: inherit;
    font-size: 12.5px;
  }

  input::-webkit-search-cancel-button { display: none; }

  .clear {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 18px;
    height: 18px;
    padding: 0;
    border: none;
    border-radius: 4px;
    background: none;
    color: var(--text-tertiary);
    cursor: pointer;
  }

  .clear:hover {
    background: var(--bg-overlay);
    color: var(--text-primary);
  }
</style>
