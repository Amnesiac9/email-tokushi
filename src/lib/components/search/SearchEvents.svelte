<script lang="ts">
  // The Events tab: calendar events with the search's words.
  import EventResults from './EventResults.svelte';
  import { messageStore } from '$lib/stores/messages.svelte';
  import { searchStore } from '$lib/stores/search.svelte';
</script>

{#if searchStore.loading && !searchStore.events.length}
  <div class="empty">Looking through your calendars…</div>
{:else if !searchStore.events.length}
  <div class="empty">No events match “{messageStore.searchText.trim()}”</div>
{:else}
  <EventResults events={searchStore.events} words={messageStore.highlight} />
{/if}

<style>
  .empty {
    padding: 48px 16px;
    text-align: center;
    font-size: var(--text-sm);
    color: var(--text-tertiary);
  }
</style>
