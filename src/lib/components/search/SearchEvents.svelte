<script lang="ts">
  // The Events tab: calendar events with the search's words, coming ones
  // first, then past ones; one opens in the calendar with its details.
  import { tick } from 'svelte';
  import Icon from '$lib/components/ui/Icon.svelte';
  import Marked from '$lib/components/ui/Marked.svelte';
  import { messageStore } from '$lib/stores/messages.svelte';
  import { searchStore } from '$lib/stores/search.svelte';
  import { calendarStore } from '$lib/stores/calendar.svelte';
  import { switchMode } from '$lib/appMode';
  import type { CalendarEvent } from '$lib/api';

  const now = Date.now();
  const upcoming = $derived(searchStore.events
    .filter(e => Date.parse(e.end) >= now)
    .sort((a, b) => Date.parse(a.start) - Date.parse(b.start)));
  const past = $derived(searchStore.events
    .filter(e => Date.parse(e.end) < now)
    .sort((a, b) => Date.parse(b.start) - Date.parse(a.start)));

  /** All-day events are dates (no zone); others are instants. */
  function startDate(e: CalendarEvent): Date {
    return e.all_day ? new Date(`${e.start.slice(0, 10)}T00:00:00`) : new Date(e.start);
  }

  function when(e: CalendarEvent): string {
    const d = startDate(e);
    const day = d.toLocaleDateString([], { weekday: 'short', month: 'short', day: 'numeric', year: d.getFullYear() === new Date().getFullYear() ? undefined : 'numeric' });
    if (e.all_day) return `${day} · All day`;
    const end = new Date(e.end);
    const t = (x: Date) => x.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });
    return `${day} · ${t(d)} – ${t(end)}`;
  }

  /** Show it in the calendar, on its day, with its details open. */
  async function open(e: CalendarEvent) {
    switchMode('calendar');
    calendarStore.goTo(startDate(e), 'day');
    // Once the day has loaded and drawn its events.
    for (let i = 0; i < 20; i++) {
      await tick();
      await new Promise(r => setTimeout(r, 50));
      const el = document.querySelector(`[data-event-id="${e.id}"]`);
      const shown = calendarStore.events.find(x => x.id === e.id);
      if (el && shown) {
        calendarStore.openPeek(shown, el);
        return;
      }
    }
  }
</script>

{#snippet list(events: CalendarEvent[], heading: string)}
  {#if events.length}
    <div class="heading">{heading}</div>
    {#each events as e (e.id)}
      <button type="button" class="event" class:cancelled={e.is_cancelled} onclick={() => open(e)}>
        <span class="bar" style:--ev={calendarStore.colorOf(e)}></span>
        <span class="text">
          <span class="title"><Marked text={e.title || '(no title)'} words={messageStore.highlight} /></span>
          <span class="when"><Icon name="clock" size={11} /> {when(e)}</span>
          {#if e.location}<span class="where"><Icon name="mapPin" size={11} /> <Marked text={e.location} words={messageStore.highlight} /></span>{/if}
          {#if e.organizer && !e.is_organizer}<span class="who"><Icon name="user" size={11} /> <Marked text={e.organizer.name || e.organizer.address} words={messageStore.highlight} /></span>{/if}
        </span>
      </button>
    {/each}
  {/if}
{/snippet}

{#if searchStore.loading && !searchStore.events.length}
  <div class="empty">Looking through your calendars…</div>
{:else if !searchStore.events.length}
  <div class="empty">No events match “{messageStore.searchText.trim()}”</div>
{:else}
  {@render list(upcoming, 'Upcoming')}
  {@render list(past, 'Past')}
{/if}

<style>
  .empty {
    padding: 48px 16px;
    text-align: center;
    font-size: var(--text-sm);
    color: var(--text-tertiary);
  }

  .heading {
    position: sticky;
    top: 0;
    z-index: 1;
    padding: 6px 12px 5px;
    border-bottom: 1px solid var(--border-subtle);
    background: var(--bg-elevated);
    font-size: var(--text-xs);
    font-weight: var(--weight-semibold);
    letter-spacing: var(--tracking-wide);
    text-transform: uppercase;
    color: var(--text-secondary);
  }

  .event {
    display: flex;
    gap: 10px;
    width: 100%;
    padding: 9px 12px;
    border: none;
    border-bottom: 1px solid var(--border-subtle);
    background: none;
    color: inherit;
    font: inherit;
    text-align: left;
    cursor: pointer;
  }

  .event:hover { background: var(--bg-overlay); }

  .bar {
    flex-shrink: 0;
    width: 4px;
    border-radius: 2px;
    background: var(--ev);
  }

  .text {
    display: flex;
    flex-direction: column;
    gap: 2px;
    min-width: 0;
  }

  .title {
    font-size: var(--text-sm);
    font-weight: var(--weight-medium);
    color: var(--text-primary);
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .cancelled .title { text-decoration: line-through; color: var(--text-tertiary); }

  .when,
  .where,
  .who {
    display: flex;
    align-items: center;
    gap: 5px;
    font-size: var(--text-xs);
    color: var(--text-tertiary);
    overflow: hidden;
    white-space: nowrap;
    text-overflow: ellipsis;
  }
</style>
