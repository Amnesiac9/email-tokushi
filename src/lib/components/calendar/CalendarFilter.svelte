<script lang="ts">
  // The calendar header's filter: a funnel button and its menu of choices.
  import { calendarStore } from '$lib/stores/calendar.svelte';
  import { messageFlagsStore } from '$lib/stores/messageFlags.svelte';
  import { FILTER_SECTIONS, type EventFilter } from '$lib/calendar/filter';

  let open = $state(false);
  let root = $state<HTMLDivElement | null>(null);

  const sections = Object.entries(FILTER_SECTIONS) as [keyof typeof FILTER_SECTIONS, (typeof FILTER_SECTIONS)[keyof typeof FILTER_SECTIONS]][];

  function checked(section: keyof EventFilter, value: string): boolean {
    return (calendarStore.filter[section] as string[]).includes(value);
  }

  /** A category's colour, from an account whose events use it. */
  function categoryColor(name: string): string {
    const e = calendarStore.events.find(x => x.categories.includes(name));
    return e ? messageFlagsStore.getTagColor(e.account_id, name) : 'var(--text-tertiary)';
  }

  function onWindowPointerDown(e: PointerEvent) {
    if (open && root && !root.contains(e.target as Node)) open = false;
  }

  function onWindowKeydown(e: KeyboardEvent) {
    if (open && e.key === 'Escape') {
      e.preventDefault();
      e.stopPropagation();
      open = false;
    }
  }
</script>

<svelte:window onpointerdown={onWindowPointerDown} onkeydown={onWindowKeydown} />

<div class="filter" bind:this={root}>
  <button
    type="button"
    class="filter-btn"
    class:active={calendarStore.filterActive}
    aria-haspopup="menu"
    aria-expanded={open}
    title="Filter events"
    aria-label="Filter events"
    onclick={() => (open = !open)}
  >
    <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
      <path d="M3 5h18l-7 8.5V19l-4 2v-7.5z"/>
    </svg>
    {#if calendarStore.filterActive}<span class="dot"></span>{/if}
  </button>

  {#if open}
    <div class="menu" role="menu" aria-label="Filter events">
      <div class="columns">
        {#each sections as [key, section] (key)}
          <div class="section">
            <div class="section-title">{section.title}</div>
            {#each section.options as [value, label] (value)}
              <button
                type="button"
                class="item"
                role="menuitemcheckbox"
                aria-checked={checked(key, value)}
                onclick={() => calendarStore.toggleFilter(key, value as never)}
              >
                <span class="check">{#if checked(key, value)}✓{/if}</span>
                {label}
              </button>
            {/each}
          </div>
        {/each}
        <div class="section">
          <div class="section-title">Categories</div>
          {#each calendarStore.categoriesInView as name (name)}
            <button
              type="button"
              class="item"
              role="menuitemcheckbox"
              aria-checked={checked('categories', name)}
              onclick={() => calendarStore.toggleFilter('categories', name)}
            >
              <span class="check">{#if checked('categories', name)}✓{/if}</span>
              <span class="swatch" style:--tag={categoryColor(name)}></span>
              <span class="name">{name}</span>
            </button>
          {:else}
            <div class="none">None on these days</div>
          {/each}
        </div>
      </div>
      <div class="sep"></div>
      <button
        type="button"
        class="item clear"
        role="menuitem"
        disabled={!calendarStore.filterActive}
        onclick={() => { calendarStore.clearFilter(); open = false; }}
      >
        <span class="check"></span>
        Show all events
      </button>
    </div>
  {/if}
</div>

<style>
  .filter {
    position: relative;
    flex-shrink: 0;
  }

  .filter-btn {
    position: relative;
    width: 30px;
    height: 30px;
    display: flex;
    align-items: center;
    justify-content: center;
    border: none;
    border-radius: 6px;
    background: transparent;
    color: var(--text-secondary);
    cursor: pointer;
  }

  .filter-btn:hover,
  .filter-btn[aria-expanded='true'] {
    background: var(--bg-overlay);
    color: var(--text-primary);
  }

  .filter-btn.active { color: var(--accent); }

  .dot {
    position: absolute;
    top: 5px;
    right: 5px;
    width: 5px;
    height: 5px;
    border-radius: 50%;
    background: var(--accent);
  }

  .menu {
    position: absolute;
    top: calc(100% + 4px);
    right: 0;
    z-index: 40;
    width: max-content;
    max-width: min(560px, calc(100vw - 40px));
    max-height: min(520px, calc(100vh - 80px));
    overflow-y: auto;
    padding: 6px;
    background: var(--bg-overlay);
    border: 1px solid var(--border-muted);
    border-radius: 8px;
    box-shadow: var(--shadow-md);
  }

  /* Sections side by side, as many as fit. */
  .columns {
    display: grid;
    grid-template-columns: repeat(3, minmax(150px, auto));
    gap: 4px 8px;
  }

  .section-title {
    padding: 6px 8px 3px;
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
    color: var(--text-tertiary);
  }

  .item {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    padding: 4px 8px;
    border: none;
    border-radius: 4px;
    background: none;
    color: var(--text-primary);
    font: inherit;
    font-size: var(--text-sm);
    text-align: left;
    white-space: nowrap;
    cursor: pointer;
  }

  .item:hover:not(:disabled) { background: var(--accent-dim); }

  .item:disabled {
    color: var(--text-disabled);
    cursor: default;
  }

  .check {
    width: 12px;
    flex-shrink: 0;
    color: var(--accent);
    font-size: var(--text-xs);
  }

  .swatch {
    width: 9px;
    height: 9px;
    flex-shrink: 0;
    border-radius: 2px;
    background: var(--tag);
  }

  .name {
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .none {
    padding: 4px 8px 4px 26px;
    font-size: var(--text-xs);
    color: var(--text-tertiary);
  }

  .sep {
    height: 1px;
    margin: 6px 2px;
    background: var(--border-subtle);
  }

  .clear { width: auto; }
</style>
