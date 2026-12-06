<script lang="ts">
  // Events found by a search: coming ones first, then past ones.  One opens
  // in the calendar, on its day, with its details (mail search's Events tab,
  // and the calendar's own search).
  import Icon from '$lib/components/ui/Icon.svelte';
  import Marked from '$lib/components/ui/Marked.svelte';
  import { calendarStore } from '$lib/stores/calendar.svelte';
  import { eventStartDate, showEvent } from '$lib/calendar/showEvent';
  import type { CalendarEvent } from '$lib/api';

  let { events, words, onopen }: {
    events: CalendarEvent[];
    /** Words to mark. */
    words:  string[];
    /** Called as one opens. */
    onopen?: (e: CalendarEvent) => void;
  } = $props();

  const now = Date.now();
  const upcoming = $derived(events
    .filter(e => Date.parse(e.end) >= now)
    .sort((a, b) => Date.parse(a.start) - Date.parse(b.start)));
  const past = $derived(events
    .filter(e => Date.parse(e.end) < now)
    .sort((a, b) => Date.parse(b.start) - Date.parse(a.start)));

  function when(e: CalendarEvent): string {
    const d = eventStartDate(e);
    const day = d.toLocaleDateString([], { weekday: 'short', month: 'short', day: 'numeric', year: d.getFullYear() === new Date().getFullYear() ? undefined : 'numeric' });
    if (e.all_day) return `${day} · All day`;
    const end = new Date(e.end);
    const t = (x: Date) => x.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });
    return `${day} · ${t(d)} – ${t(end)}`;
  }

  function open(e: CalendarEvent) {
    onopen?.(e);
    showEvent(e);
  }
</script>

{#snippet list(events: CalendarEvent[], heading: string)}
  {#if events.length}
    <div class="heading">{heading}</div>
    {#each events as e (e.id)}
      <button type="button" class="event" class:cancelled={e.is_cancelled} onclick={() => open(e)}>
        <span class="bar" style:--ev={calendarStore.colorOf(e)}></span>
        <span class="text">
          <span class="title"><Marked text={e.title || '(no title)'} {words} /></span>
          <span class="when"><Icon name="clock" size={11} /> {when(e)}</span>
          {#if e.location}<span class="where"><Icon name="mapPin" size={11} /> <Marked text={e.location} {words} /></span>{/if}
          {#if e.organizer && !e.is_organizer}<span class="who"><Icon name="user" size={11} /> <Marked text={e.organizer.name || e.organizer.address} {words} /></span>{/if}
        </span>
      </button>
    {/each}
  {/if}
{/snippet}

{@render list(upcoming, 'Upcoming')}
{@render list(past, 'Past')}

<style>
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
    /* (Buttons default to flex-start: the colour bar needs the full height.) */
    align-items: stretch;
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
