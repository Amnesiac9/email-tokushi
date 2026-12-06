<script lang="ts">
  // Events found by the header's search box, in place of the grid.
  import EventResults from '../search/EventResults.svelte';
  import { calendarStore } from '$lib/stores/calendar.svelte';

  const words = $derived(calendarStore.searchText.trim().split(/\s+/).filter(Boolean));
</script>

<div class="cal-search">
  <div class="bar">
    <span class="title">Search results</span>
    <span class="count">
      {#if calendarStore.searchLoading && !calendarStore.searchResults.length}Searching…{:else}{calendarStore.searchResults.length} event{calendarStore.searchResults.length === 1 ? '' : 's'}{/if}
    </span>
    <button type="button" class="back" onclick={() => calendarStore.clearSearch()}>Back to the calendar (Esc)</button>
  </div>
  <div class="results">
    {#if calendarStore.searchLoading && !calendarStore.searchResults.length}
      <div class="empty">Looking through your calendars…</div>
    {:else if !calendarStore.searchResults.length}
      <div class="empty">No events match “{calendarStore.searchText.trim()}”</div>
    {:else}
      <EventResults events={calendarStore.searchResults} {words} onopen={() => (calendarStore.searchShown = false)} />
    {/if}
  </div>
</div>

<style>
  .cal-search {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
  }

  .bar {
    display: flex;
    align-items: baseline;
    gap: 10px;
    padding: 10px 14px 8px;
    border-bottom: 1px solid var(--border-subtle);
    flex-shrink: 0;
  }

  .title {
    font-size: var(--text-sm);
    font-weight: var(--weight-semibold);
    color: var(--text-primary);
  }

  .count {
    font-size: var(--text-xs);
    color: var(--text-tertiary);
  }

  .back {
    margin-left: auto;
    border: none;
    background: none;
    color: var(--text-tertiary);
    font: inherit;
    font-size: var(--text-xs);
    cursor: pointer;
  }

  .back:hover {
    color: var(--text-primary);
    text-decoration: underline;
  }

  .results {
    flex: 1;
    min-height: 0;
    overflow-y: auto;
  }

  .empty {
    padding: 48px 16px;
    text-align: center;
    font-size: var(--text-sm);
    color: var(--text-tertiary);
  }
</style>
